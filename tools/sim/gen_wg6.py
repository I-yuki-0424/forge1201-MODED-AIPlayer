#!/usr/bin/env python3
"""World generation data of the server's chunk loading (tools/sim/src/serve/gen.rs, unit W6 of TASK-20261203-089), read from the server jar,
written to data/wg6-1.21.1.json:
  creature_probability  worldgen/biome/*.json: biome (without namespace) -> creature_spawn_probability (MobSpawnSettings, default 0.1)
  disable_mob_generation  worldgen/noise_settings/*.json: settings id -> disable_mob_generation
  flat_default          the default flat preset (FlatLevelGeneratorSettings.getDefault): layers bottom-up as [block, height], biome
Usage: python3 -I tools/sim/gen_wg6.py SERVER_JAR"""
import json, os, sys, zipfile

def main():
    z = zipfile.ZipFile(sys.argv[1])
    out = {"creature_probability": {}, "disable_mob_generation": {}}
    for n in sorted(z.namelist()):
        if n.startswith("data/minecraft/worldgen/biome/") and n.endswith(".json"):
            b = json.loads(z.read(n).decode())
            out["creature_probability"][n.rsplit("/", 1)[1][:-5]] = b.get("creature_spawn_probability", 0.1)
        if n.startswith("data/minecraft/worldgen/noise_settings/") and n.endswith(".json"):
            s = json.loads(z.read(n).decode())
            out["disable_mob_generation"]["minecraft:" + n.rsplit("/", 1)[1][:-5]] = s.get("disable_mob_generation", False)
    # FlatLevelGeneratorSettings.getDefault: bedrock 1, dirt 2, grass_block 1 over plains (the built-in, not a data file)
    out["flat_default"] = {"layers": [["minecraft:bedrock", 1], ["minecraft:dirt", 2], ["minecraft:grass_block", 1]], "biome": "minecraft:plains"}
    path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "data", "wg6-1.21.1.json")
    with open(path, "w") as f:
        json.dump(out, f, sort_keys=True, separators=(",", ":"))
        f.write("\n")
    print(path, len(out["creature_probability"]), "biomes")

main()
