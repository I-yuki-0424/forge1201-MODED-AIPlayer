# Unit a3a: the Litematica page on the Rust bot host (placements, preview, build from a placement, materials)

Unit a3a of REMAINING-WORK-20261206 item A3 (TASK-20261206-093) makes the console's Litematica page work with `BOT_RUNTIME=rust`: the seven
RemoteWorkService members `syncPlacements`, `litematicPreview`, `createBuildFromPlacement`, `materialCheck`, `materialStock`, `supply` and
`stageMaterials` no longer answer 501. The reference is the JS service: service/jobs.js (`syncPlacements`, `createBuildFromPlacement`,
`_builderFor`), service/litematic.js (preview, material containers incl. shulker boxes, the difference), service/operator.js (`supply`).

## What runs where

| Member | Where | How |
| :-- | :-- | :-- |
| `syncPlacements(bot)` | host | `sync_placements {bot?}`: the placements of the bot's Syncmatica client (or of the first online bot, by name, whose list has arrived), the JS row shape (`id, name, fileName, owner, lastModifiedBy, pos, dimension, rotation, mirror, subRegions, hash, litematicVersion, dataVersion`); 404 with the JS message when no bot has a list |
| download | host | `sync_fetch {placement, bot?}`: starts the download through the bot's client and answers `{state: "pending"}`; the console asks again every 250 ms (at most 75 s; the host expires a download after 60 s, as syncmatica.js). Done: the bytes' hash is checked again and the file is stored as `jobs/sm-<hash>.litematic` (0600, written to a `.part` file and renamed), answered `{state: "done", file, bytes, bot, placement}`. A stored file with the right hash is not downloaded again (this replaces litematic.js's 2-minute cache) |
| `litematicPreview(spec)` | host + console | `litematic_preview {file, pos, rotation, mirror, subRegions, origin?}`: litematic parse, `place` (rotation / mirror), the station builder's `plan_build` (zones 1, area) as builder.rs plans it; the console adds `name` and `dim` from the placement row. Same keys as JS: `name, size, origin, dim, count, materials, unsupported, skipped, ignoredSubRegions` |
| `createBuildFromPlacement(spec)` | console + host | download (above), then `create_construct` with the stored file and the placement's pos / rotation / mirror and dim; `spec.origin` moves the placement so that the box's corner is there (pos + origin - placed origin, the placed origin from `litematic_preview`), as jobs.js. The crew is needed at creation (`bots`, or `bot`), as for `createConstruct` on this runtime. The view gets `syncmatica: {id, hash, ignoredSubRegions}` on the console side (the host's construct spec has no such key) |
| `builder: 'legacy'` | - | 501 with a clear message (the old station builder over a placement; the construct builder is the default) |
| `materialStock()`, `materialCheck(spec)`, `stageMaterials()` | console | litematic.js's own methods, run over this service's RCON (operator.js `rcon`, the client the JS service opens; 503 without RCON). No bot is involved. `materialStock`'s `block` per container comes from the host's world store (`block_at`) |
| `supply(id, bot?)` | console | operator.js's rule over the host's build-job view (station builder, `build_from`): materials split over the job's bots (or the named one) with the scaffold-stair cobblestone margin; `give` over RCON. `layers` is the job box's `y1 - y0 + 1`, which is the plan's `maxY - minY + 1` for the host's plans (ground top under the origin) |

The host gives every served bot a Syncmatica client on `syncmatica:main` (fabric_bot.js attaches one unless `SYNCMATICA=0`; the host follows the
same variable). Its payloads are written from the bot's own brain: `litematica::SyncBrain` wraps the service brain and, after each tick, writes
the queued `request_download` on the bot's connection and takes the client's events (download done / failed). The service thread never touches a
connection and a slow download never blocks the control socket.

Files: `rust/aipbot/src/host/service/litematica.rs` (new: the box, the brain wrapper, the three methods, their closed validation), small hooks in
proto.rs (three method names, one `Method::Litematica` variant, one parse arm), mod.rs (the module, the `syncs` field, the channel at connect, the
wrapper, one handle arm); `src/work/service/remote_litematica.js` (new: the seven members), one install line in remote.js.

## Security

The three methods are closed: `bot` a bot name, `placement` a UUID, `file` a plain `.litematic` name of `jobs/` (`litematic_name_ok`: no `/`,
no leading dot), coordinates bounded (x/z +-29 999 000, y +-4096), rotation and mirror from Syncmatica's lists, `subRegions` 0..10 000, unknown
keys refused. The stored file name is derived from the placement's hash (a UUID by construction, checked again), so no console input names a
path. Preview reads at most 32 MiB (as construct.rs). The downloaded bytes are bounded by the client (32 MiB, syncmatica.rs).

## Still 501 and why

- `builder: 'legacy'` for a placement: the old station-builder path over a Syncmatica file is the comparison builder; on the Rust host
  `createLayout` / `build_from` exist, but the placement path is not wired to them (owner direction: construct is the builder).
- `stage_materials` stays `not_ported` on the HOST protocol (the console never calls it): unpacking is RCON only and runs in the console.
- The host's `kit_bot`, `rcon` and the other operator RCON members are other units' scope.

## Tests

Rust (`cargo test a3a`, 7 tests in litematica.rs): the three methods parse; 12 bad arguments refused (path in `file`, non-UUID placement,
fractional / out-of-range coordinates, unknown rotation, negative subRegions, unknown keys, missing pos); the wire (`proto::parse`) routes them and
refuses a bad one with its id; the stored file name stays in `jobs/`; the placement row's JS shape; the download round trip through the box
(fetch -> one `request_download` in the outbox, a second ask does not send again -> the server's chunk and `finished_litematic` -> pump -> done,
the entry taken; an unknown placement 404); the preview of `tests/fixtures/litematic/sorter-cell.litematic` rotated (origin = the placed origin,
count > 0, materials, ignoredSubRegions, `origin` moving the box without changing the plan, garbage refused). proto.rs's
`every_method_parses_and_the_rest_is_refused` lists the three methods.

JS (`tests/test_work_remote_litematica_pure.js`, in tests/suite.txt): remote.js against a fake host and an injected RCON: placements forwarded
(404 passed on), the download polled (pending twice, the same bot asked again), the preview's keys in the JS order with name and dim, bad origin /
missing placement 400, unknown placement 404; the build from a placement: legacy 501, no crew 400, bad tile 400, `origin` shifting pos exactly as
jobs.js, the name cleaned, the dim; supply's split and margin; materialStock (loose + boxed, the insert-only `any` container skipped, the block from
the host), materialCheck's rows; request ids unique (the borrowed methods call through the service); without RCON 503.
`tests/test_work_remote_pure.js` checks `deleteJob` instead of `stageMaterials` in its 501 list.

Not run: a live run against a Syncmatica server (no servers in this unit, brief A3).
