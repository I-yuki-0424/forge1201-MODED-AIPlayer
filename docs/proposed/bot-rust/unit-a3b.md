# Unit a3b: the structure library and builds of a stored structure on the Rust bot host

Unit a3b of REMAINING-WORK-20261206 item A3 makes the console's structure pages and "build this structure" work with `BOT_RUNTIME=rust`
(`RemoteWorkService`, src/work/service/remote.js) instead of answering 501.

## What now works on the Rust host

| member | where it runs | how |
|---|---|---|
| `listStructures`, `structureDetail`, `structureFile`, `structureLayer`, `putStructure`, `editStructure`, `deleteStructure`, `generate` | console process | structures.js's own methods borrowed onto the proxy (as `createLayout` already is) |
| `createBuild` (a build job from a stored structure, `ops` applied) | console reads the structure, the host builds | jobs.js `createBuild` borrowed; it ends in the proxy's `_buildFrom`: the blueprint is written to the host's `jobs/`, then `build_from` |
| `deleteJob` of a build job | host | new method `delete_job` (rust/aipbot/src/host/service/build_admin.rs) |
| `repairJob` of a build job | host | new method `repair_job` (same file) |

**Why the library runs in the console process.** The library is pure file and data work with no bot (read, normalise, edit and write `.nbt`
files); structures.js already does exactly that, and blueprint.js's NBT reader, `applyOps` and `stats` have no Rust port outside the
builder (which another branch rewrites). Borrowing the JS methods is the smallest correct change and keeps one behaviour. The host never
reads `structures/`: a build gets its blueprint as a file the console writes into the host's `jobs/` (`_jobsDir()`, the data dir the host
names in its hello), which the console and host containers already share (compose profile `rust`, the console's data dir mounted into
the host). The proxy creates `<dataDir>/structures` at start; `_dirty()` on the proxy only emits `change` (nothing of the library is in
state.json).

**Path safety.** Structure names pass structures.js `_file` (STRUCT_NAME `^[a-z0-9][a-z0-9_-]{0,47}$`) before any path is built; a
`createBuild` checks the name again. `delete_job` / `repair_job` take a job id by the existing closed `job_id_arg` (plain, at most 24
bytes); `delete_job` removes only `<data>/jobs/<file>` of the job and only when that name passes `nbt_name_ok` again.

**Behaviour as jobs.js.** `delete_job`: refused (`conflict`, "cancel it first") while the job is running or paused, `ready`, finished and
cancelled jobs go; the bots' orders are cancelled and their record's job cleared; the blueprint copy is removed. `repair_job`: every stuck
unit is requeued (`requeueStuck(now)` without a filter); when some were, `repairs` restarts at 0, a finished job runs again and the bots of a
running job that have no worker get one. Answer `{requeued, job}`.

## Still 501, and why

- `createBuild` with no `bots` (or with `range`): the host takes the crew at creation (as `createLayout`, `createConstruct`); JS picks every
  idle bot at `startJob`. `botsInRange` is another unit's.
- `deleteJob` / `repairJob` of pit and construct jobs: the host answers `not_ported` (those registries are other units' work).
- The host method `create_build` stays `not_ported`: the console never calls it (it calls `build_from`).
- Build jobs are not saved in state.json (builder.rs: "rebuilding a build job after a host restart" is not ported).

## Tests

`cargo test a3b` (rust/aipbot/src/host/service/build_admin.rs), 6 tests: both methods parse; bad ids (traversal, number, missing, extra key,
too long) are refused; a finished job is deleted with its file; running and paused jobs are refused and `ready` is deleted; a job whose file
name is not plain never deletes outside `jobs/`; repair requeues a stuck unit, resets `repairs` and runs a finished job again. proto.rs
`every_method_parses_and_the_rest_is_refused` lists the two new methods. The JS side was checked by hand in node:20 (generate, list,
detail, layer, edit, file, delete, refused names, `createBuild` refusals). Acceptance: `/mnt/data/forgeaip-play/briefs/a3test.sh a3b 6`.
