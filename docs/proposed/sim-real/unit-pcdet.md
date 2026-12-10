# Unit pcdet: place_c's outside client made repeatable on the simulated CI (TASK-20261208-094)

The simulated CI test `place_c` gave two `[det]` hashes for one commit: bc17fcd8 or affd2f4e, depending on the run (REMAINING-WORK D1). The
cause was its second client, the Syncmatica sharing bot `Sh0`. It is a mineflayer bot in the test's own Node process and reaches the
lockstep host over TCP (`SIM_GAME_PORT`, `rust/aipbot/src/host/sim_tcp.rs`), not over the in-process path. Two wall-time races in the
harness clock (`scripts/sim/front/follow.js`) let the time of its packets depend on the operating system. Both are fixed. place_c now
gave one hash in 6 of 6 runs (three under 8 to 12 extra busy cores). Two full simulated CI runs gave the same `[det]` on all 11 tests,
with the same verdicts as the base commit.

The bc17fcd8/affd2f4e pair of the lat runs (base commits eaba6baa and b3d23c6d) was never traced. Its link to these causes is inferred:
the same client, and those runs part before t=2400, around Sh0's phase (t656 to t700). The traces below are on this branch (base 7b823ee5).

## 1. How it was found

Two new diagnostics, both off by default:

- `SIM_TRACE=ext`: every packet of an outside client in both directions, with its tick (`[ext] t676 Sh0 > chunk_batch_received 5`).
  `follow.js` also prints its grants, requests and the outside counts at each change (`[follow] t676 grant 680`, `[follow] t676 ext 676 1,0,5551,5504657`).
  It costs little time, unlike `SIM_TRACE=2`. With `SIM_TRACE=2` (every packet) the race did not show in two runs.
- `SIM_DET_CLIENTS=1`: every `[det] t=` line also gives each client's own packet count and hash in each direction.
  This shows which client's stream parted first.
- The host now counts bytes from an outside client that reach the server while a grant runs (`[det-late] ...` lines and a summary at the
  stop). These bytes can only be written after the grant began, so they land at a wall-time tick. The count was 0 in every run after the first fix.

Runs below are in `/mnt/data/forgeaip-play/t26/out/`, all with `TESTS="place_c move_b tags"` and JOBS=3 unless stated, history in `simci-t094-pcdet/`.

### Cause 1: a grant on stale outside counts (two sockets)

Runs `simci-1209-0236-b52183ab-pcdet-x1` (64a49214) and `-0238-...-pcdet-x2` (50b0ea00) were traced with `SIM_TRACE=ext SIM_DET_EVERY=20 SIM_DET_CLIENTS=1`.
They first part between t660 and t680, in client `tcp0` (Sh0). x1 sent Sh0's `chunk_batch_received` at t676 and x2 sent it at t677:

```
x1: [follow] t675 ext 676 1,0,5551,5504657      <- this connection's clock event of t676: the server sent Sh0 a chunk batch
    [follow] t676 req temps_sample
    [follow] t676 ext 676 1,0,5557,5504657      <- Sh0's answer is in
    [follow] t676 grant 680
    [ext]    t676 Sh0 > chunk_batch_received 5
x2: [follow] t676 req temps_sample
    [follow] t676 grant 680                     <- granted on the counts of t675
    [follow] t676 ext 676 1,0,5551,5504657
    [ext]    t677 Sh0 > chunk_batch_received 5  <- the answer came during the grant
```

`follow.js` moves its clock on the service connection's clock events (`remote`, RemoteWorkService). It reads the outside client's
counts (`ext`: connections, closed, bytes in, bytes out) only from its own host connection. In x2 the service connection's event of t676 came first.
The harness's timer at t676 fired and sent a request, and when the request was answered `check()` granted to 680. It compared Sh0's sockets
with the counts of t675, so it missed the chunk batch the server had sent at t676. Sh0 then read the batch and answered during the
grant, at whatever tick the game had reached.

Fix (`follow.js` `extReady`): with an outside client, the harness grants only once its own connection's clock event of the current
time is in (`extT >= now()`). That event carries the counts of that tick. The check sits inside `extReady`, so the 5 s "not settled"
fallback and its log line still apply if the event never came.

### Cause 2: one tick's bytes in one TCP read or in two

With fix 1, four runs (`-0252` to `-0255`, `pcdet-a1`..`a4`) gave 64a49214 and `[det-late]` 0. Run `-0256-f748bc0c-pcdet-a5`, under 8
extra busy cores, gave 4da75e39, still with 0 late bytes. The traced loaded run `-0257-f748bc0c-pcdet-l1` (4da75e39) parts from x1 at t661, in Sh0's
packet order inside one tick:

```
x1: [ext] t661 Sh0 > custom_payload 199         l1: [ext] t661 Sh0 > chunk_batch_received 5
    [ext] t661 Sh0 > chunk_batch_received 5         [ext] t661 Sh0 > custom_payload 199
```

The bridge thread (`sim_tcp.rs`) moves the server's bytes to the socket whenever it polls (2 ms), so one tick's packets (a Syncmatica
`custom_payload` and a chunk batch) crossed in one TCP read in one run and in two reads in the next. `follow.js` handed each read
to the client as soon as the tick's count covered it. When the parts came in separate event-loop turns, the client finished its
Syncmatica answer before reading the batch. When they came together, it read the batch first. Its two packets then went out in either order.

Fix (`follow.js` `deliver`): nothing is handed over until every byte up to the current tick's count has crossed the socket. Each
outside socket then gets those bytes as one `data` event. What the client reads, and in what pieces, now depends only on game time.
A socket that has ended gets what it has.

## 2. Changes

- `scripts/sim/front/follow.js`: `extT` and the check in `extReady`. `deliver` waits for the whole count and sends one data event per socket.
  The trace covers `SIM_TRACE=1|2|ext` and the outside counts.
- `rust/aipbot/src/host/sim.rs`: `SIM_DET_CLIENTS`, and the late-bytes counter and log (`[det-late]`, not `[det]`, so no hash reader sees it).
- `rust/aipbot/src/host/sim_front.rs`: `SIM_TRACE=ext` and `det_clients()`. `rust/aipbot/src/net/mem.rs`: `Peer::external()`.
- `tests/test_t26_clock_pure.js`: two cases. (1) Outside client: no grant while the service connection is ahead of the host
  connection's counts. (2) A tick's bytes split over two writes reach the client as one data event, and only once all have arrived. Both fail on the old follow.js and pass now.

The game, the server and the bots are unchanged. Only the harness's timing of the outside client changed, so place_c's hash moves
(before: 64a49214, 50b0ea00 or 4da75e39, depending on the run; now always 4da75e39). Its verdict does not change.

## 3. Acceptance

place_c, `TESTS="place_c move_b tags"`, JOBS=3, commit 446de8e6 (both fixes):

| run | load | place_c `[det]` | move_b | tags | late / not settled |
|---|---|---|---|---|---|
| 1209-0300-446de8e6-pcdet-b1 | 8 busy cores | 4da75e3927de620a | 3d41be01355fbce2 | e4726cc9aa106986 | 0 / 0 |
| 1209-0302-446de8e6-pcdet-b2 | none | 4da75e3927de620a | 3d41be01355fbce2 | e4726cc9aa106986 | 0 / 0 |
| 1209-0303-446de8e6-pcdet-b3 | none | 4da75e3927de620a | 3d41be01355fbce2 | e4726cc9aa106986 | 0 / 0 |
| 1209-0305-446de8e6-pcdet-b4 | 12 busy cores | 4da75e3927de620a | 3d41be01355fbce2 | e4726cc9aa106986 | 0 / 0 |
| 1209-0306-446de8e6-pcdet-b5 | none | 4da75e3927de620a | 3d41be01355fbce2 | e4726cc9aa106986 | 0 / 0 |
| 1209-0307-446de8e6-pcdet-b6 | 8 busy cores | 4da75e3927de620a | 3d41be01355fbce2 | e4726cc9aa106986 | 0 / 0 |

Full simulated CI (11 tests). Base = this branch's parent 7b823ee5 (main at the start of the unit), run `1209-0314-7b823ee5-pcdet-base`.
Fix runs: `1209-0321-446de8e6-pcdet-full1` and `1209-0324-446de8e6-pcdet-full2`. Both fix runs gave identical `[det]` on all 11 tests.
They differ from the base only in place_c:

| test | verdict (base = fix) | `[det]` base | `[det]` full1 = full2 |
|---|---|---|---|
| build_ci | FAIL, 698 wrong cells | 07d6c2d99367301a | same |
| build_t | PASS, 0 wrong cells | 471c8868c3ca6c79 | same |
| container_b | PASS | e017da44ca420ba4 | same |
| mine_b | PASS | a77d628e306386ba | same |
| move_a | PASS 4/4 | e84ea6e379a31f47 | same |
| move_b | FAIL 0/1 (since unit chunks) | 3d41be01355fbce2 | same |
| move_n | PASS 4/4 | f3e6c864c09bc629 | same |
| place_a | PASS 4/4 | 23aa523e8841bd24 | same |
| place_b | PASS | 74900feb598d416e | same |
| place_c | FAIL, 1156 wrong cells | 64a492144a71232e (one of its two) | **4da75e3927de620a** |
| tags | PASS 2/2 | e4726cc9aa106986 | same |

Checks: `tests/test_t26_clock_pure.js` passes. aipbot `cargo +1.99.1 fmt --check` passes except for one diff at mem.rs:240 (`batch_model`), which main 7b823ee5 already has (unit chunks). No Rust test suite was run: only clippy and the CI builds, and `clippy --all-targets -D warnings` is clean
(`scripts/pc/rust.sh`). `scripts/sim/wallclock_lint.sh` reports ok.

## 4. Open

- An RCON command at a standstill that makes the server send to an outside client (`tellraw @a` while Sh0 is online) reaches the harness on the
  RCON socket. The `ext` event of the same tick comes on the host socket, and `extT` does not order two events of one tick. The host's
  grant cut (`sim.rs`, bytes out changed in a tick) covers most of it. It matters only if the client answers such a packet. `[det-late]`
  would show it, and it stayed at 0 in every run here.
- `follow.js` still counts all outside sockets' bytes in one sequence. With two outside clients at once, which socket's read came first is wall
  time. Only place_c has an outside client, and it has one.
- The 5 s "not settled" fallback is wall time by design (a dead socket must not hang a test). It never fired here.
