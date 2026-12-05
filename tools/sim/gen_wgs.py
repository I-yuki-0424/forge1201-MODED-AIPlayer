#!/usr/bin/env python3
"""World generation data of the structures (tools/sim/src/wg/structure/, unit W4 of TASK-20261203-089), read from the server jar, written to
data/wgs-1.21.1.json:
  structures      worldgen/structure/*.json: id -> the structure, verbatim except "biomes" resolved from the biome tags to a sorted list of biome ids
  structure_sets  worldgen/structure_set/*.json: id -> the set, verbatim except a concentric_rings placement's "preferred_biomes" resolved the same way;
                  "order" lists the set ids in registry order (the jar's file order, as the built-in registry loads them)
  templates       structure/**.nbt: id -> [sizeX, sizeY, sizeZ] (StructureTemplate.getSize)
  jigsaws         the templates' jigsaw blocks per palette (see jigsaws()); templates without any are left out
  tags            biome tags read by structure code: id -> sorted biome ids
  pools           worldgen/template_pool/**.json: id -> [fallback, [[weight, element], ...]] with element as element() writes it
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

def nbt_read(data):
    """an uncompressed NBT root compound as Python values (lists, dicts, ints, strings)"""
    pos = [0]
    def rd(fmt):
        v = struct.unpack_from(">" + fmt, data, pos[0]); pos[0] += struct.calcsize(">" + fmt); return v[0]
    def name():
        n = rd("H"); s = data[pos[0]:pos[0] + n].decode("utf-8", "replace"); pos[0] += n; return s
    def payload(t):
        if t == 1: return rd("b")
        if t == 2: return rd("h")
        if t == 3: return rd("i")
        if t == 4: return rd("q")
        if t == 5: return rd("f")
        if t == 6: return rd("d")
        if t == 7: n = rd("i"); pos[0] += n; return None
        if t == 8: return name()
        if t == 9:
            et = rd("b"); n = rd("i")
            return [payload(et) for _ in range(n)]
        if t == 10:
            out = {}
            while True:
                ct = rd("b")
                if ct == 0: return out
                k = name(); out[k] = payload(ct)
        if t == 11: n = rd("i"); return [rd("i") for _ in range(n)]
        if t == 12: n = rd("i"); return [rd("q") for _ in range(n)]
        raise ValueError(t)
    t = rd("b"); name()
    return payload(t)

def jigsaws(nbt):
    """per palette, the template's jigsaw blocks in StructureTemplate's order (blocks with nbt, sorted by y, x, z):
    [x, y, z, front, top, name, target, pool, joint, placement_priority, selection_priority]"""
    pals = nbt["palettes"] if "palettes" in nbt else [nbt.get("palette", [])]
    out = []
    for pal in pals:
        lst = []
        for b in nbt.get("blocks", []):
            st = pal[b["state"]]
            if st["Name"] != "minecraft:jigsaw" or "nbt" not in b:
                continue
            front, top = st["Properties"]["orientation"].split("_")
            n = b["nbt"]
            x, y, z = b["pos"]
            lst.append([x, y, z, front, top, n.get("name", ""), n.get("target", ""), n.get("pool", ""), n.get("joint", ""),
                        n.get("placement_priority", 0), n.get("selection_priority", 0)])
        lst.sort(key=lambda j: (j[1], j[0], j[2]))
        out.append(lst)
    return out

def element(e):
    """a pool element without its processors: [type, location or feature or [elements], projection]"""
    t = e["element_type"].replace("minecraft:", "")
    if t == "empty_pool_element":
        return ["empty"]
    if t == "list_pool_element":
        return ["list", [element(x) for x in e["elements"]], e["projection"]]
    if t == "feature_pool_element":
        return ["feature", e["feature"], e["projection"]]
    return ["legacy" if t == "legacy_single_pool_element" else "single", e["location"], e["projection"]]

def main(jar):
    out = {"structures": {}, "structure_sets": {}, "order": [], "templates": {}, "jigsaws": {}, "pools": {}}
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
                t = nbt_read(gzip.decompress(z.read(n)))
                size = t.get("size")
                if size is None or len(size) != 3:
                    sys.exit("no size in " + n)
                out["templates"][key] = size
                js = jigsaws(t)
                if any(js):
                    out["jigsaws"][key] = js
            elif n.startswith("data/minecraft/worldgen/template_pool/") and n.endswith(".json"):
                key = "minecraft:" + n[len("data/minecraft/worldgen/template_pool/"):-5]
                j = json.loads(z.read(n).decode())
                out["pools"][key] = [j["fallback"], [[e["weight"], element(e["element"])] for e in j["elements"]]]
        # the biome tags structure code reads directly (OceanMonumentStructure)
        out["tags"] = {t: sorted(resolve_biomes(z, "#" + t)) for t in ["minecraft:required_ocean_monument_surrounding"]}
    dst = os.path.join(os.path.dirname(os.path.abspath(__file__)), "data", "wgs-1.21.1.json")
    with open(dst, "w") as f:
        json.dump(out, f, separators=(",", ":"), sort_keys=True)
        f.write("\n")
    print(dst, len(out["structures"]), "structures,", len(out["structure_sets"]), "sets,", len(out["templates"]), "templates,", len(out["jigsaws"]), "with jigsaws,", len(out["pools"]), "pools")

if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
