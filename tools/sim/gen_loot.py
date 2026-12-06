#!/usr/bin/env python3
"""The loot tables and structure spawn lists of the test server (tools/sim/src/serve/loot.rs, structs.rs), read from the game itself, written
to data/loot-1.21.1.json:
  tables      every block, entity, chest and dispenser loot table, verbatim from data/minecraft/loot_table/{blocks,entities,chests,dispensers,pots}/**.json
              (chests, dispensers, pots: unit W9, the generated containers' loot), keyed by the table id
              without the namespace (blocks/stone, entities/sheep/white);
  tags        the item, entity type and enchantment tags the tables name (resolved to their member ids, nested tags expanded);
  structures  per structure with spawn_overrides (worldgen/structure/*.json): its type, terrain adaptation and the overrides by MobCategory
              ({bounding_box, spawns: [[type, weight, min, max]]});
  drops_like  BlockBehaviour.Properties.dropsLike from the decompiled Blocks.java (wall_torch -> torch: the other block's loot table).
Usage: python3 -I tools/sim/gen_loot.py SERVER_JAR BLOCKS_JAVA   (e.g. /mnt/data/forgeaip-play/fabric/1.21.1/base/versions/1.21.1/server-1.21.1.jar
       /mnt/data/forgeaip-play/vanilla/1.21.1/src/net/minecraft/world/level/block/Blocks.java)"""
import json, sys, zipfile, os, re

TAGS = {"item": ["cluster_max_harvestables", "creeper_drop_music_discs"], "entity_type": ["skeletons"], "enchantment": ["smelts_loot"],
        "worldgen/structure": ["on_treasure_maps"]}   # ExplorationMapFunction's default destination (unit W9)

def bare(s):
    return s[len("minecraft:"):] if s.startswith("minecraft:") else s

def tag(z, kind, name, seen=()):
    out = []
    for v in json.loads(z.read("data/minecraft/tags/%s/%s.json" % (kind, name)))["values"]:
        v = v["id"] if isinstance(v, dict) else v
        if v.startswith("#"):
            if v not in seen:
                out += tag(z, kind, bare(v[1:]), seen + (v,))
        else:
            out.append(bare(v))
    return out

def main(jar, blocks_java):
    out = {"tables": {}, "tags": {}, "structures": {}, "drops_like": {}}
    for part in open(blocks_java).read().split("public static final Block ")[1:]:
        n = re.search(r'register\(\s*"([a-z0-9_]+)"', part)
        d = re.search(r'dropsLike\((?:Blocks\.)?([A-Z0-9_]+)\)', part)
        if n and d:
            out["drops_like"][n.group(1)] = d.group(1).lower()
    with zipfile.ZipFile(jar) as z:
        for n in sorted(z.namelist()):
            p = "data/minecraft/loot_table/"
            if n.startswith(p) and n.endswith(".json") and (n.startswith(p + "blocks/") or n.startswith(p + "entities/") or n.startswith(p + "chests/") or n.startswith(p + "dispensers/") or n.startswith(p + "pots/")):
                out["tables"][n[len(p):-5]] = json.loads(z.read(n))
            s = "data/minecraft/worldgen/structure/"
            if n.startswith(s) and n.endswith(".json"):
                j = json.loads(z.read(n))
                if j.get("spawn_overrides"):
                    ov = {cat: {"bounding_box": o["bounding_box"], "spawns": [[bare(e["type"]), e["weight"], e["minCount"], e["maxCount"]] for e in o["spawns"]]} for cat, o in j["spawn_overrides"].items()}
                    out["structures"][os.path.basename(n)[:-5]] = {"type": bare(j["type"]), "terrain_adaptation": j.get("terrain_adaptation", "none"), "overrides": ov}
        for kind, names in TAGS.items():
            for t in names:
                out["tags"]["%s/%s" % (kind, t)] = tag(z, kind, t)
    path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "data", "loot-1.21.1.json")
    with open(path, "w") as f:
        json.dump(out, f, separators=(",", ":"), sort_keys=True)
    print(path, len(out["tables"]), "tables", len(out["structures"]), "structures")

if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
