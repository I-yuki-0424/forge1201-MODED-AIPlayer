# Documentation map

Start of a session: search the knowledge-DB and run `schedule_check` (runtime state lives there since MASTER_GUIDANCE v11), then read
[core/GOAL.md](core/GOAL.md) (purpose, DPOD link) or [ARCHITECTURE.md](ARCHITECTURE.md) only for the sections the task needs. The rules are
[core/MASTER_GUIDANCE.xml](core/MASTER_GUIDANCE.xml); [core/STATE.yaml](core/STATE.yaml) is a frozen v10 snapshot (history, not updated).

| Where | What | Changes how |
| :-- | :-- | :-- |
| `core/` | Rules (`MASTER_GUIDANCE.xml`), goal (`GOAL.md`), frozen v10 state (`STATE.yaml`). Read only the parts a task needs. | Edited in place; `STATE.yaml` no longer updated |
| [ARCHITECTURE.md](ARCHITECTURE.md) | Original design spec: FML3 bridge, registry injector, middleware, process model | Rarely; code wins on conflict |
| [LESSONS.md](LESSONS.md) | Incidents and the rule each one produced (read before changing LFS, Node, ports) | Append |
| `references/` | Facts: [variable_map.md](references/variable_map.md) (env vars, IPC), `forge-fml3/` (Forge source copies used to reverse-engineer the handshake, LGPL-2.1, not built), `PROJECTSTART_MANUAL` moved to archive | Rarely |
| `proposed/` | Specs and open work. **Start with [REMAINING-WORK-20261206.md](proposed/REMAINING-WORK-20261206.md)**: everything still to do, ordered by dependency. The Rust server: [FABRIC-ENGINE-v1.md](proposed/FABRIC-ENGINE-v1.md) with one page per ported unit in `proposed/fabric-engine/` (`unit-*.md`, the differential test `dt.md`, the generation oracle `wg-oracle.md`, the 2026-12-03 audits `audit-*.md`), SIM-SERVER-v1 (its use as the CI backend). The Rust bot: `proposed/bot-rust/` (one page per module of `rust/aipbot`), CORE-RUST-v1. Efficiency: `proposed/efficiency/unit-*.md` (measured before/after of each unit, the repeatable simulated CI, the move_b fix). Builder: CONSTRUCT-FAULTS-v1, CIRCUIT-CLASSES-v1, MAIN-STORAGE-v1. RL and ML: ROADMAP-20261030, RL-TRAINING-v2, SIM-RUST-v1, SCENARIO-v1, TRAIN-STATUS-v1, MOE-v1/v2, RL-MOVE-v3, WORKERS-v1, ACCEPTANCE-v1, OWNER-LIST-5. The fabric-engine, bot-rust and efficiency pages describe implemented work but stay here because several hundred source comments cite these paths. | New spec = new file; a unit page is written by the unit that did the work |
| `implemented/` | One file per finished system: BOT-RUST-v1, BUILD-v2, WORK-CONSOLE-v1, TEST-WORLDS-T26 (the binding test standard), CI-v1, SIM-PARITY-v1, NAV-v1, NATIVE-v1, SKILLS-v1, COMMAND-STACK-v1 (binding architecture), MIGRATION-1.21.1, SYNCMATICA-v1, OPS-GATE-DEPLOY-v1 (main-stage gate, auto-deploy), the trained experts (MOVE-v3, PIT-EXPERT-v1, EXPERTS-v1, ROUTE-v1), worlds and tooling. [REAL-WORLD-VERIFICATION-v1.md](implemented/REAL-WORLD-VERIFICATION-v1.md) is the earlier measuring standard (history since the play world was deleted) | Append a dated status note when figures go stale; do not rewrite history |
| `guides/` | How-to: [AI_DEBUGGING.md](guides/AI_DEBUGGING.md); `guides/briefs/` = the shared instructions given to unit agents (COMMON, DT, WG, EFF) | Edited |
| `archive/` | History: before the 2026-10-30 cleanup, plus the 2026-03/04 task notes and superseded proposals archived on 2026-12-06 ([archive/README.md](archive/README.md)). Not maintained | Never |

## Knowledge-DB

Everything under `docs/` is indexed automatically after each push (search path prefix
`repos/forge1201-MODED-AIPlayer/`), which makes it searchable from every other repo's sessions. Two
consequences:

1. Give each doc a specific first heading and a one-sentence opening: the index summarises from them.
2. Problems that cost real time (cause, fix, failed attempts) go to the knowledge-DB as a `rare-case`
   note (`record_memory`), not only here. This repo's entries are tagged `forge1201-moded-aiplayer`.
   Short rule-shaped lessons also go to [LESSONS.md](LESSONS.md).

Related notes already in the knowledge-DB: `repo-notes/decision-process-order-driven/` (research method
failures: e.g. check a positive control before trusting a null result), `LLM-records/` (operational fixes).

## Task workflow

1. Pick or create the task in the knowledge-DB (schedule entry + one memory record, MASTER_GUIDANCE `<task_tracking>`); large specs go to `proposed/` and are referenced by `spec_ref`.
2. Implement; run `npm test` (see [../CLAUDE.md](../CLAUDE.md) for the docker command).
3. Record the change and `smoke_status` in the knowledge-DB, move the spec to `implemented/`, commit as
   `TASK:<id> <type>: <description>`, push.
