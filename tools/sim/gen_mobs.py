#!/usr/bin/env python3
"""The mob tables of the test server (tools/sim/src/serve/mob), read from the game itself, written to data/mobs-1.21.1.json:
  biomes   per overworld biome: the spawners by MobCategory ([type, weight, minCount, maxCount]) and the spawn costs (MobSpawnSettings), from
           the server jar's data/minecraft/worldgen/biome/*.json (what BiomeDefaultFeatures built them into);
  loot     the entity loot tables of the mobs the server models, verbatim from data/minecraft/loot_table/entities/*.json;
  resist   Block.getExplosionResistance per block name, from minecraft-data 1.21.1 blocks.json (`resistance`).
Usage: python3 -I tools/sim/gen_mobs.py SERVER_JAR MINECRAFT_DATA_DIR   (e.g. /mnt/data/forgeaip-play/fabric/1.21.1/base/versions/1.21.1/server-1.21.1.jar
       node_modules/minecraft-data/minecraft-data/data/pc/1.21.1)"""
import json, sys, zipfile, os

MOBS = ["zombie", "skeleton", "creeper", "spider", "cow", "pig", "sheep", "chicken", "iron_golem"]

def main(jar, mcdata):
    out = {"biomes": {}, "loot": {}, "resist": {}}
    with zipfile.ZipFile(jar) as z:
        for n in sorted(z.namelist()):
            if n.startswith("data/minecraft/worldgen/biome/") and n.endswith(".json"):
                b = json.loads(z.read(n))
                name = os.path.basename(n)[:-5]
                sp = {cat: [[e["type"].replace("minecraft:", ""), e["weight"], e["minCount"], e["maxCount"]] for e in lst] for cat, lst in b.get("spawners", {}).items()}
                costs = {k.replace("minecraft:", ""): [v["charge"], v["energy_budget"]] for k, v in b.get("spawn_costs", {}).items()}
                out["biomes"][name] = {"spawners": sp, "costs": costs, "temperature": b.get("temperature"), "precipitation": b.get("has_precipitation")}
        for m in MOBS:
            out["loot"][m] = json.loads(z.read("data/minecraft/loot_table/entities/%s.json" % m))
    for b in json.load(open(os.path.join(mcdata, "blocks.json"))):
        out["resist"][b["name"]] = b.get("resistance", 0)
    path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "data", "mobs-1.21.1.json")
    with open(path, "w") as f:
        json.dump(out, f, separators=(",", ":"), sort_keys=True)
    print(path, len(out["biomes"]), "biomes", len(out["resist"]), "blocks")

if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
