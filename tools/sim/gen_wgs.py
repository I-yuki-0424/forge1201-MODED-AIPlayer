#!/usr/bin/env python3
"""World generation data of the structures (tools/sim/src/wg/structure/, unit W4 of TASK-20261203-089), read from the server jar, written to
data/wgs-1.21.1.json:
  structures      worldgen/structure/*.json: id -> the structure, verbatim except "biomes" resolved from the biome tags to a sorted list of biome ids
  structure_sets  worldgen/structure_set/*.json: id -> the set, verbatim except a concentric_rings placement's "preferred_biomes" resolved the same way;
                  "order" lists the set ids in registry order (the jar's file order, as the built-in registry loads them)
  templates       structure/**.nbt: id -> [sizeX, sizeY, sizeZ] (StructureTemplate.getSize; the blocks are not needed for starts and boxes)
Usage: python3 -I tools/sim/gen_wgs.py SERVER_JAR   (e.g. /mnt/data/forgeaip-play/fabric/1.21.1/base/versions/1.21.1/server-1.21.1.jar)"""
import gzip, json, os, struct, sys, zipfile

def resolve_biomes(z, ref, seen=None):
    """the biomes of a biome tag reference ("#minecraft:x"), a biome id or a list of them, as HolderSet resolves them"""
    if isinstance(ref, list):
        out = set()
        for r in ref:
            out |= resolve_biomes(z, r, seen)
        return out
    if not ref.startswith("#"):
        return {ref}
    seen = seen or set()
    if ref in seen:
        return set()
    seen.add(ref)
    ns, path = ref[1:].split(":", 1)
    out = set()
    for v in json.loads(z.read("data/%s/tags/worldgen/biome/%s.json" % (ns, path)).decode())["values"]:
        v = v["id"] if isinstance(v, dict) else v
        out |= resolve_biomes(z, v, seen)
    return out

def nbt_size(data):
    """the "size" list of an uncompressed NBT compound (the template's three ints), by walking the tags"""
    pos = [0]
    def rd(fmt):
        v = struct.unpack_from(">" + fmt, data, pos[0]); pos[0] += struct.calcsize(">" + fmt); return v[0]
    def name():
        n = rd("H"); s = data[pos[0]:pos[0] + n].decode("utf-8", "replace"); pos[0] += n; return s
    found = {}
    def payload(t, path):
        if t == 1: rd("b")
        elif t == 2: rd("h")
        elif t == 3: return rd("i")
        elif t == 4: rd("q")
        elif t == 5: rd("f")
        elif t == 6: rd("d")
        elif t == 7: n = rd("i"); pos[0] += n
        elif t == 8: name()
        elif t == 9:
            et = rd("b"); n = rd("i")
            vals = [payload(et, path + [i]) for i in range(n)]
            if path == ["size"]: found["size"] = vals
        elif t == 10:
            while True:
                ct = rd("b")
                if ct == 0: break
                payload(ct, path + [name()])
        elif t == 11: n = rd("i"); pos[0] += 4 * n
        elif t == 12: n = rd("i"); pos[0] += 8 * n
        return None
    t = rd("b"); name(); payload(t, [])
    return found.get("size")

def main(jar):
    out = {"structures": {}, "structure_sets": {}, "order": [], "templates": {}}
    with zipfile.ZipFile(jar) as z:
        for n in z.namelist():  # registry order = file order in the jar
            if n.startswith("data/minecraft/worldgen/structure_set/") and n.endswith(".json"):
                key = "minecraft:" + n.split("/")[-1][:-5]
                j = json.loads(z.read(n).decode())
                p = j["placement"]
                if "preferred_biomes" in p:
                    p["preferred_biomes"] = sorted(resolve_biomes(z, p["preferred_biomes"]))
                out["structure_sets"][key] = j
                out["order"].append(key)
        for n in sorted(z.namelist()):
            if n.startswith("data/minecraft/worldgen/structure/") and n.endswith(".json"):
                key = "minecraft:" + n.split("/")[-1][:-5]
                j = json.loads(z.read(n).decode())
                j["biomes"] = sorted(resolve_biomes(z, j["biomes"]))
                out["structures"][key] = j
            elif n.startswith("data/minecraft/structure/") and n.endswith(".nbt"):
                key = "minecraft:" + n[len("data/minecraft/structure/"):-4]
                size = nbt_size(gzip.decompress(z.read(n)))
                if size is None or len(size) != 3:
                    sys.exit("no size in " + n)
                out["templates"][key] = size
    dst = os.path.join(os.path.dirname(os.path.abspath(__file__)), "data", "wgs-1.21.1.json")
    with open(dst, "w") as f:
        json.dump(out, f, separators=(",", ":"), sort_keys=True)
        f.write("\n")
    print(dst, len(out["structures"]), "structures,", len(out["structure_sets"]), "sets,", len(out["templates"]), "templates")

if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
