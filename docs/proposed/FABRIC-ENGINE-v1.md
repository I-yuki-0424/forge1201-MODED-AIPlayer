# FABRIC-ENGINE-v1: the Rust server as a Fabric 1.21.1 server (owner 2026-12-03)

The owner (2026-12-03): make the Rust server literally compatible with a Fabric server. It must accept Fabric clients, run Fabric mods, wrap a jar,
run as fast as possible in full test mode, and run at 20 ticks/s or a faster rate (vanilla `/tick` or Carpet) for people. Every element, bugs and
processing order included, must match, because the owner's test contraptions depend on them. Restriction from the same day: mods are needed only in
normal mode (20 ticks/s or more). Full test mode is the Rust engine alone, plus original mods small enough to port to Rust.

## 1. Two modes, two engines

| Mode | Engine | Mods | Clock | Who |
| :-- | :-- | :-- | :-- | :-- |
| normal | the wrapped jar (Fabric 1.21.1 + the profile's mods), started by `aipserver run` | every Fabric mod of the profile, and any jar the owner adds | 20 ticks/s; `--tps N` (N >= 20) at start, `/tick rate` or Carpet afterwards | people, Fabric clients, the owner's contraptions |
| test | `forgeaip-sim serve` (tools/sim, Rust), driven in lockstep by `aipbot sim serve` | none (ported originals only: simple-autopickup, Syncmatica's server side) | as fast as the CPU allows (`--speed max`) or k x wall | the bots' CI |

There is no single engine for both modes. A Rust reimplementation cannot load Java mods, which are bytecode patched in by Mixin. The JVM, in turn, is
the speed limit that test mode removes. So in normal mode the game is Mojang's own code, unmodified apart from the start-up tick rate. In test mode the
Rust engine carries the parity burden, and the parity audit (section 4) measures it against the decompiled 1.21.1 server, function by function.

## 2. Normal mode: `aipserver run` (rust/aipserver)

```bash
tools/aipserver-mod/build.sh                                   # the start-up tick rate mod (JDK 21 container), prints its jar
RCON_PASSWORD=... aipserver run --jar fabric-server-mc.1.21.1-loader.0.20.1-launcher.1.1.2.jar --dir /mnt/data/.../srv \
    --mods /mnt/data/forgeaip-play/tw/w121/mods [--mod extra.jar]... [--tps 40 --control-mod build/libs/aipserver-1.0.0.jar] \
    [--world-from /mnt/data/forgeaip-play/sim/worlds/<seed>] [--prop key=value]... [--heap 3G] [--java /path/to/java] [--dry-run]
```

- It wraps any server jar: the Fabric launcher (which fetches its libraries on the first start), a vanilla jar, or another loader's.
- It writes `eula.txt` and `server.properties`: the test worlds' settings (docker/tw/compose.yaml) as defaults for missing keys, `--prop` over everything,
  and every other key kept. It binds 127.0.0.1 by default and refuses RCON without a password. The password comes from `RCON_PASSWORD` in the
  environment, never from argv.
- It links the mods into `mods/` as symlinks and replaces only its own links. A regular file there belongs to the owner and stays.
- It copies a pristine world in when the directory has none.
- It then `exec`s java, so SIGTERM reaches the JVM, whose shutdown hook saves the world.
- `--tps N` refuses N < 20, following the owner's restriction. The aipserver mod (tools/aipserver-mod, 40 lines, Fabric API lifecycle event) runs
  vanilla's `tickRateManager().setTickRate(N)` once the server has started, and changes nothing else.

## 3. Test mode: the Rust engine against vanilla 1.21.1 (static audit 2026-12-03)

The reference is the decompiled 1.21.1 server. Loom built it with Mojang names (`tools/aipserver-mod`, `genSourcesWithVineflower`) into
`/mnt/data/forgeaip-play/vanilla/1.21.1/src`, which is kept out of git. Five audits compare tools/sim with it function by function, citing file:line on
both sides: [tick pipeline](fabric-engine/audit-1-tick.md), [redstone and pistons](fabric-engine/audit-2-redstone.md),
[fluids, items, hoppers](fabric-engine/audit-3-fluids-items.md), [player logic](fabric-engine/audit-4-player.md),
[inventory of missing mechanics](fabric-engine/audit-5-missing.md). The line numbers are those of 2026-12-03 (main a9ef670f).

Block-state facts the data files lack are read from the running game, not guessed from names. `-Daipserver.dump=FILE` on a wrapped server (Fabric API
and aipserver only) writes `tools/sim/data/blockfacts-1.21.1.json`: conductor, push reaction, sturdy faces (full, centre, rigid), signal source,
analog output, random ticking, replaceable, burn and ignite odds, lava ignition, light, skylight, motion blocking and block entity, for all 26,684 states.

Size of the gap (audit 5): 125 mechanics, of which 8 exact, 28 approximate and 89 missing. Porting them is about 57,000 Rust lines, about 27,000 of
which matter heavily to contraptions. Mobs alone are about 29,000 lines.
