# Unit a3d: stored scripts, routines and the remaining operator commands on the Rust bot host

Unit a3d of REMAINING-WORK-20261206 item A3 (TASK-20261206-093, 2026-12-07) moves the console's script library, its routines and six of
the operator commands that answered 501 under `BOT_RUNTIME=rust` into the Rust host (`aipbot serve`); three commands stay 501, each with
its reason.

## What a stored script is

The same JSON `{name, steps}` the work layer runs: script.js `validate` (ported as `work::bot::script::validate`) and `runScript` over
the bot's work env (env.js `botEnv`, ported as `BotEnv`). The library is the built-in scripts (script.js BUILT_IN, the generated
`rust/aipbot/src/work/jobs/pit_scripts.json`) plus the operator's own, one file `<data>/scripts/<name>.json` each: the JS service's
layout, so a console switched between runtimes keeps its scripts. Before this unit the host already ran a script sent whole
(`run_script`, used by remote.js `envFactory(bot).runRemote` and the `tags` test); the stored-script API and routines answered 501.

## What now works on the Rust host

| Console member / command | Host | How |
| :-- | :-- | :-- |
| `listScripts()` | `list_scripts {}` | built-in first, then every valid file in name order (a file may stand in for a built-in name: then `builtIn` false); bad files are skipped with a note |
| `putScript(sc)` | `put_script {script}` | validated in the protocol (size cap `MAX_SCRIPT`, script.js rules, name `a-z0-9_-` max 32 = the file name, never a path); a built-in name is refused; written as a temporary file renamed over `<name>.json` |
| `deleteScript(name)` | `delete_script {name}` | an operator's script only (404 for a built-in or unknown one); removes `<name>.json` and the file it was loaded from, only inside `<data>/scripts` |
| `runScript(bot, name)` | `list_scripts` + `run_script` | remote.js reads the stored script and sends it as `envFactory(...).runRemote` does; the outcome comes as the `script` event. The job's policy / box that library.js adds for a bot in a job are not sent (null) |
| `startRoutine(bot, name, {pauseMs})` | `start_routine {name, script, pauseMs}` | script.js `runLoop` (`scripts.rs`): rounds until Stop / cancel or five failures in a row (`gave_up`), pause `pauseMs` (500..60000) times 2^fails up to 16; runs as a job's run of the bot (`Kind::Job`), refused while a command, a script or a pit worker runs; progress in the bot view (`script`, `routine` {rounds, fails, since, last}); the end is a `script` event and a note `<bot>: routine <name> <ended> after N rounds` |
| `stop` command | | ends a routine too (commands.js), never a one-off script |
| `say {text}` | `run_command` | bot.chat; 1-100 characters, not `/`, no control characters |
| `teleport {player \| x,y,z [,dim]}` | `run_command` | RCON `[execute in <dim> run ]tp <bot> <dest>`; refused while the setting `teleport` is off; a player name must match `[A-Za-z0-9_]{1,16}` (stricter than the JS, which let a bad name through when x, y, z were also given) |
| `come {player?}` | `run_command` | RCON `list`, the named player or the first one that is not a bot of this host, `data get entity <p> Pos`, then the action layer's move_to |
| `expert_walk {x,y,z}`, `expert_escape {[x,y,z]}` | `run_command` | env.expertMove / expertEscape (with NAV on: the walker; else refused, as before in the work env) |
| `bridge {x,y,z, job?, item?}` | `run_command` | bridge.js `workOver`: the free cell beside the work cell at the feet's level (abyss standCells / plan), the bridge segments (`bridge` with keep), mine / place / nothing, back over the route by `sneak_walk` (unlay) or env.goBack; ended `stuck` when the work is done but the way back failed |

Files: `rust/aipbot/src/host/service/scripts.rs` (store, protocol arguments, routine loop, `Book` of running routines),
`rust/aipbot/src/host/service/operator.rs` (argument checks of commands.js `_checkArgs`, RCON reply parsing, the commands); one-line hooks
in `proto.rs` (`Method::Scripts`, METHODS, NOT_PORTED), `mod.rs` (`run_command`, `handle`, the view, Stop) and `brain.rs` (`run_op`);
`src/work/service/remote.js` forwards the five members.

## What still answers 501, and why

- `trades`, `trade`: bot/trade.js opens a villager's merchant window and runs the trade state machine (offers, prices, sold-out slots);
  the Rust client has no merchant window. A port of its own (client window + trade.js), not a short sequence of existing skills.
- `break_bedrock`: bot/bedrock.js, the bedrock exploit's frame (setting `bedrockExploit`, off by default): a port of its own.

The 501 message names the module and this page.

## Tests (filter `a3d`, 11 tests)

- `scripts.rs`: `a3d_parse_takes_the_four_methods`, `a3d_parse_refuses_bad_arguments` (paths, bad names, bad steps, too large, pause out
  of range, unknown keys), `a3d_store_round_trip` (put / list / get / replace / delete as files), `a3d_built_ins_stay`,
  `a3d_load_skips_bad_files_and_names_by_the_script`, `a3d_routine_loop_counts_like_run_loop` (gave_up after five, backoff, cancel =
  stopped), `a3d_book_views_only_the_running_routine`.
- `operator.rs`: `a3d_op_args_like_commands_js`, `a3d_tp_command_and_rcon_replies`, `a3d_names_and_the_501_list`.
- `tests/host_scripts_a3d.rs`: `a3d_scripts_and_operator_commands_over_the_socket` (the real socket: store round trip on the data dir,
  refusals, routines refused, the six commands taken, bad arguments invalid, the three left 501).
- `proto.rs`'s method table test covers the four new methods.

Not measured: a routine, `come`, `teleport` or `bridge` on a live world (no server was started in this unit, as the brief requires).
