# Unit b2nav: the walker waits at the edge of its loaded chunks (B2, 2026-12-07)

The walker no longer ends a walk as `unreachable` when its plan gets nowhere only because the chunks toward the goal have not arrived yet;
it waits for them (bounded) and plans again. The client's chunk-batch answer now follows vanilla 1.21.1 exactly.

## Cause (evidence)

T26 `move_a` under heavy machine load (REMAINING-WORK B1): 11 of 12 trials ended `unreachable`, why "no move gets the bot any closer
(every way is closed or unsafe)", expanded 9000, after 20-85 s, every bot standing exactly on a chunk border of its travel axis
(x 304, 192, 144, -176; z 400, 208, 144, -48), 1 600-1 900 blocks short; on a quiet machine 10/12 pass. The server paces chunk sending
by the client's `chunk_batch_received` answer; under load the bot walks to the edge of what it has, the planner reads the unloaded cells
as unknown/closed, its partial plan's best node is the start, and `nav/go.rs` (`planned.path.len() <= 1`) returned `unreachable` at once.

## Change

- `nav/go.rs`: `chunk_edge_ahead` (some column within `CHUNK_EDGE` = 4 blocks of the bot, on the goal's side, is in a chunk the bot does
  not have) and `wait_chunks` (polls of 500 ms up to `CHUNK_WAIT_MS` = 30 s per spot; stops at cancel or the caller's deadline). Where an
  empty plan ended the walk, a non-surface walk first waits: chunks arrived -> plan again (the wait is not a segment, and it skips the
  "N segments without getting closer" count); budget spent -> `unreachable` as before; no missing chunk ahead -> `unreachable` at once,
  as before. The waited time is in the result's `detail.nav.chunkWaitMs`.
- `nav/env.rs`: `Env::loaded_at(cell)` (default: the bot's world has the cell's chunk), so tests can script chunk arrival.
- Journey layer (`work/bot/journey.rs`, `travel.rs`, `route.rs`): checked; a journey walk is one `env.travel` = one `go` call with no
  give-up rule of its own, so the walker's change covers it. `travel.rs::has_exit` already counts unloaded cells as an exit.
- `net/mod.rs` chunk-batch estimate against `ChunkBatchSizeCalculator` (vanilla 1.21.1 source): clamps (avg/3, avg*3), weight cap 49,
  start (2 000 000 ns, 1) and the answer 7 000 000 / avg were the same (in ms). Two differences fixed: a batch of 0 chunks changed the
  estimate (Rust clamped an infinite sample to avg*3; vanilla skips it, `if (i > 0)`), and a finished packet with no start packet timed
  0 ms (vanilla: since the calculator was made). Now in nanoseconds with an int weight, as the Java. The timing itself was already right:
  both packets are handled on the connection's reader thread when they are read (as vanilla's handlers on the netty thread), so the
  host's tick and the number of bots in it do not inflate the estimate.

## Tests

`tests/nav_chunks_b2nav.rs`: the edge counts only on the goal's side; chunks that arrive after three polls -> `Arrived(1500)` (the walk
plans again); a way closed inside loaded chunks -> `NoEdge` with no wait (unreachable as fast as before); chunks that never come ->
`GaveUp(30000)`. `net::tests::b2nav_batch_average_is_vanillas`: the estimate against the Java formula step by step over 60 batches.
Not covered by a unit test: a whole `go` walk on a world store whose chunks arrive (needs a chunk-feeding harness); the simulated CI's
move tests run the walker end to end.

## What to look for in the next T26 run

`move_a` / `move_b` failures with `unreachable` on a chunk border should be gone; walks that waited show `detail.nav.chunkWaitMs` > 0.
An `unreachable` with `chunkWaitMs` 30000 means the server did not send the chunks within 30 s (look at the server's load, not the
walker). A timeout of the test's own deadline with large `chunkWaitMs` means the waiting itself ate the trial's time.
