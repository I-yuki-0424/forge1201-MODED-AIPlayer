# Unit a3c: jobs come back after a host restart, bots go back to their jobs (REMAINING-WORK A3)

Unit a3c makes the Rust bot host (`aipbot serve`) bring build and pit jobs back from `state.json` after a restart and send their bots back to
work, as the JS service does (service/index.js `restore`, jobs.js `_rebuild`, workers.js `_resume`), and ports the crew members of the console.

## What works now on the Rust host

- **Restart** (`rust/aipbot/src/host/service/resume.rs`, called by `restore()` in mod.rs after `construct_restore`): build jobs are rebuilt
  from their structure file (`jobs/<spec.file>`, the ledger with `maxAttempts: 6` as JS's rebuild) and pit jobs from their spec (box, lanes,
  method, road, plants, dim, depot -> policy). A job that was running comes back running when `resumeJobs` is not false, else paused; finished
  and cancelled stay (JS: `ready` comes back `paused`). The crew (`bots`) and the posts (`homes`, the ledger's `adopt`) come back. A job that
  cannot be rebuilt (file gone, bad spec) is dropped with a note and its bots come back without a job (JS `this.jobs.has(b.job)`). Other
  kinds are still kept verbatim.
- **Progress** (beyond JS, asked for by the brief): `save()` writes build jobs (they were not saved at all before) and, for build and pit jobs,
  `homes` and `done` (region -> ranges `[first, last]` of done units; JS ignores the extra key, so the console can still switch runtimes).
  A restore marks those units done again (crew.rs `restore_done`, settled as `done` settles them): a pit's gated layer is read again before
  the front moves past it, so the world stays the truth. Restored values are closed: known regions, units in range, checked bot names.
- **Back to work**: a bot that comes online (a new connection) gets its pit worker / build worker again (`jobs_resume`, next to
  `construct_resume` in the pass); a worker recorded for the old connection is replaced.
- **Dimension change**: a build worker now enters the job's dimension through a tagged gate like the pit worker (`_enterDim`: walk to the
  origin with `gateOnly`), and a `wrong_dimension` end resumes it after 2 s (JS `setTimeout(_resume, 2000)`) instead of retiring it; a failed
  entry (`enter_failed`) is retried by the idle supervisor, as JS `_watchResume`. Pit workers already did this; they now also resume when the
  bot comes back online (JS `spawn` -> `_resume`), which a dimension change through a reconnect needs.
- **Protocol** (closed, proto.rs): `assign {id, bots}`, `unassign {id, bots}`, `resume_bot {name}`; `start_job` / `pause_job` of a build job
  and `start_job` of a paused construct job (a job restored paused must be startable). remote.js forwards `assign`, `unassign`,
  `unassignMany`, `resumeBot` (no longer 501).

## Still 501

- `kitBot` (operator.js: RCON `give` against the kit minimums; the console holds RCON, the host does not need it) and `leavePit` (needs the
  work env's `exit.leave_pit` as a one-off order with the job box): not small enough to fit this unit cleanly; left for a later unit.
- Auto-kit before a worker starts (needs `kitBot`).

## Tests (FILTER `a3c`, 8 tests)

- resume.rs: `a3c_pit_progress_round_trips`, `a3c_build_progress_round_trips` (save -> JSON text -> fresh ledger -> same done ranges, posts,
  progress), `a3c_gated_layer_is_read_again_after_restore`, `a3c_adopt_refuses_what_does_not_fit`, `a3c_states_and_names_as_js`,
  `a3c_saved_pit_box_is_checked`, `a3c_wire_assign_unassign_resume_bot` (parsing and refused arguments).
- tests/host_service.rs: `a3c_pit_and_build_jobs_come_back_after_a_restart` (state.json -> restore over the socket -> pit job running with its
  4 done units, the build job with a missing file dropped and its bot freed; assign / unassign / resume_bot with refusals; pause; save ->
  the same spec, bots, homes and done). `state_json_of_the_js_service_round_trips` now keeps a job of an unknown kind verbatim (a pit job is
  rebuilt).
