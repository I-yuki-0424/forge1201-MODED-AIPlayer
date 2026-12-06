# Unit DT1: the differential test against the real Fabric 1.21.1 server

Unit DT1 built the differential test (tools/dt-mod, `forgeaip-sim dt`, scripts/dt/run.sh, compare.py, catalogue.py and 62 scenarios in
tools/sim/dt) and fixed what it found in tools/sim; the full account (how to run it, results per scenario before and after, remaining
differences and their causes, unseedable vanilla randomness) is docs/proposed/fabric-engine/dt.md.

- Now matching vanilla: 41 of 62 scenarios dump identically step by step (10 before): redstone dust, torches, burnout, repeaters and
  locking, comparators, observers, pistons incl. slime and 0-tick, quasi-connectivity, buttons and levers, hoppers, droppers, dispensers
  (items, buckets), fluids incl. waterlogging, cobble and obsidian, bubble columns, gravity blocks, concrete, anvils, ice and snow, grass,
  item entities, zombies, placement states, breaking, buckets.
- Left: crafter, bone meal, trees, projectile and shulker dispensing not implemented; random-tick draws for crops and fire, one explosion
  cell, one comparator setup tick, a tripwire drop and a scaffolding item push not found; villagers and a few item scenarios are not
  deterministic on the real side (Entity.random of items, ShufflingList).
- Tests: `dt_*` (12) in tools/sim/src/serve/dt.rs.
