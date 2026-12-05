#!/usr/bin/env python3
"""World generation data of the noise stage and the biome sources (tools/sim/src/wg/, unit W1 of TASK-20261203-089), read from the game itself,
written to data/wg-1.21.1.json:
  noise         worldgen/noise/*.json: id -> [firstOctave, [amplitudes]]
  df            worldgen/density_function/**.json: id -> the function, verbatim
  settings      worldgen/noise_settings/*.json without surface_rule and spawn_target (other units read those): id -> settings
  surface_rule  (unit W2) each noise settings' surface_rule, verbatim: id -> rule
  carvers       (unit W2) worldgen/configured_carver/*.json without debug_settings, "replaceable" resolved from the block tags to a sorted
                list of block ids: id -> carver
  biomes        (unit W2) worldgen/biome/*.json: id -> [temperature, temperature_modifier ("none"|"frozen"), [air carvers in order]]
  configured    (unit W3a) worldgen/configured_feature/*.json verbatim: id -> feature
  placed        (unit W3a) worldgen/placed_feature/*.json verbatim: id -> placed feature
  biome_features (unit W3a) each biome's "features": id -> [[placed feature ids of GenerationStep.Decoration step k], ...]
  block_tags    (unit W3a) every block tag of data/minecraft/tags/block resolved to its blocks in the tag's own order (getRandomElementOf
                draws from that list): "minecraft:x" -> [ids]
  biome_params  MultiNoiseBiomeSourceParameterList presets (overworld = OverworldBiomeBuilder's list, nether), in list order, from the oracle
                mod's biome_parameters.json (scripts/wg/oracle.sh with "biomeParameters": true): id -> [[tmin, tmax, hmin, hmax, cmin, cmax, emin,
                emax, dmin, dmax, wmin, wmax, offset, biome], ...] as quantized longs (Climate.quantizeCoord)
Floats: Java reads Codec.FLOAT fields with Float.parseFloat(text); the port reads them as f64 then f32. The script checks that this double
rounding gives the same float for every spline location, derivative and value, so the JSON numbers can stay as they are.
Usage: python3 -I tools/sim/gen_wg.py SERVER_JAR BIOME_PARAMETERS_JSON
       (e.g. /mnt/data/forgeaip-play/fabric/1.21.1/base/versions/1.21.1/server-1.21.1.jar /mnt/data/forgeaip-play/wg/w1params/1/biome_parameters.json)"""
import json, os, struct, sys, zipfile
from fractions import Fraction

def f32_exact(text):
    """the float nearest to the decimal text (round half to even), as Float.parseFloat"""
    q = Fraction(text)
    lo = struct.unpack('<f', struct.pack('<f', float(q)))[0]  # one candidate; check its neighbours
    bits = struct.unpack('<I', struct.pack('<f', lo))[0]
    cands = []
    for d in (-1, 0, 1):
        b = bits + d if lo >= 0 else bits - d
        if 0 <= b < 2 ** 32:
            v = struct.unpack('<f', struct.pack('<I', b))[0]
            if v == v and abs(v) != float('inf'):
                cands.append(v)
    best = min(cands, key=lambda v: (abs(Fraction(v) - q), struct.unpack('<I', struct.pack('<f', v))[0] & 1))
    return best

def via_double(x):
    return struct.unpack('<f', struct.pack('<f', x))[0]

def check_floats(node, raw, path, bad):
    """raw: the same JSON parsed with numbers kept as text"""
    if isinstance(node, dict):
        if 'coordinate' in node and 'points' in node:
            for p, rp in zip(node['points'], raw['points']):
                for k in ('location', 'derivative'):
                    if f32_exact(rp[k]) != via_double(p[k]):
                        bad.append((path, k, rp[k]))
                if isinstance(p['value'], (int, float)):
                    if f32_exact(rp['value']) != via_double(p['value']):
                        bad.append((path, 'value', rp['value']))
        for k in node:
            check_floats(node[k], raw[k], path + '/' + k, bad)
    elif isinstance(node, list):
        for i, (a, b) in enumerate(zip(node, raw)):
            check_floats(a, b, path + '/' + str(i), bad)

def resolve_tag(z, ref, seen=None):
    """the blocks of a block tag reference ("#minecraft:x") or of a block id, as Tags resolve them"""
    if not ref.startswith("#"):
        return {ref}
    seen = seen or set()
    if ref in seen:
        return set()
    seen.add(ref)
    ns, path = ref[1:].split(":", 1)
    out = set()
    for v in json.loads(z.read("data/%s/tags/block/%s.json" % (ns, path)).decode())["values"]:
        v = v["id"] if isinstance(v, dict) else v
        out |= resolve_tag(z, v, seen)
    return out

def resolve_tag_ordered(z, ref, out, seen):
    """a block tag's blocks in the order Tag loading keeps them (entries in file order, nested tags expanded in place, first one wins)"""
    if not ref.startswith("#"):
        if ref not in out:
            out.append(ref)
        return out
    if ref in seen:
        return out
    seen.add(ref)
    ns, path = ref[1:].split(":", 1)
    for v in json.loads(z.read("data/%s/tags/block/%s.json" % (ns, path)).decode())["values"]:
        resolve_tag_ordered(z, v["id"] if isinstance(v, dict) else v, out, seen)
    return out

def check_plain_floats(j, raw, path, bad):
    """every non-integer number of a carver config must read the same through a double as Float.parseFloat"""
    if isinstance(j, dict):
        for k in j:
            check_plain_floats(j[k], raw[k], path + "/" + k, bad)
    elif isinstance(j, list):
        for i, (a, b) in enumerate(zip(j, raw)):
            check_plain_floats(a, b, path + "/" + str(i), bad)
    elif isinstance(j, float) and f32_exact(raw) != via_double(j):
        bad.append((path, raw))

def main(jar, params):
    out = {"noise": {}, "df": {}, "settings": {}, "biome_params": {}, "surface_rule": {}, "carvers": {}, "biomes": {},
           "configured": {}, "placed": {}, "biome_features": {}, "block_tags": {}}
    bad = []
    with zipfile.ZipFile(jar) as z:
        for n in sorted(z.namelist()):
            if n.startswith("data/minecraft/worldgen/configured_carver/") and n.endswith(".json"):
                key = "minecraft:" + n.split("/")[-1][:-5]
                text = z.read(n).decode()
                j = json.loads(text)
                check_plain_floats(j, json.loads(text, parse_float=str, parse_int=str), key, bad)
                j["config"].pop("debug_settings", None)
                j["config"]["replaceable"] = sorted(resolve_tag(z, j["config"]["replaceable"]))
                out["carvers"][key] = j
            elif n.startswith("data/minecraft/worldgen/biome/") and n.endswith(".json"):
                key = "minecraft:" + n.split("/")[-1][:-5]
                j = json.loads(z.read(n).decode())
                c = j.get("carvers", {}).get("air", [])
                out["biomes"][key] = [j["temperature"], j.get("temperature_modifier", "none"), [c] if isinstance(c, str) else c]
                out["biome_features"][key] = [[f] if isinstance(f, str) else f for f in j.get("features", [])]
            elif n.startswith("data/minecraft/worldgen/configured_feature/") or n.startswith("data/minecraft/worldgen/placed_feature/"):
                kind = "configured" if "configured_feature" in n else "placed"
                key = "minecraft:" + n.split("/", 4)[4][:-5]
                text = z.read(n).decode()
                j = json.loads(text)
                check_plain_floats(j, json.loads(text, parse_float=str, parse_int=str), key, bad)
                out[kind][key] = j
            elif n.startswith("data/minecraft/tags/block/") and n.endswith(".json"):
                key = "minecraft:" + n[len("data/minecraft/tags/block/"):-5]
                out["block_tags"][key] = resolve_tag_ordered(z, "#" + key, [], set())
        for n in sorted(z.namelist()):
            for kind in ("noise", "density_function", "noise_settings"):
                p = "data/minecraft/worldgen/%s/" % kind
                if n.startswith(p) and n.endswith(".json"):
                    key = "minecraft:" + n[len(p):-5]
                    text = z.read(n).decode()
                    j = json.loads(text)
                    check_floats(j, json.loads(text, parse_float=str, parse_int=str), key, bad)
                    if kind == "noise":
                        out["noise"][key] = [j["firstOctave"], j["amplitudes"]]
                    elif kind == "density_function":
                        out["df"][key] = j
                    else:
                        out["surface_rule"][key] = j.pop("surface_rule", None)
                        j.pop("spawn_target", None)
                        out["settings"][key] = j
    if bad:
        sys.exit("floats that read differently through a double: %s" % bad[:10])
    for k, v in json.load(open(params)).items():
        out["biome_params"][k] = v
    dst = os.path.join(os.path.dirname(os.path.abspath(__file__)), "data", "wg-1.21.1.json")
    with open(dst, "w") as f:
        json.dump(out, f, separators=(",", ":"), sort_keys=True)
        f.write("\n")
    print(dst, len(out["noise"]), "noises,", len(out["df"]), "functions,", len(out["settings"]), "settings,",
          {k: len(v) for k, v in out["biome_params"].items()}, "biome entries,",
          len(out["surface_rule"]), "surface rules,", len(out["carvers"]), "carvers,", len(out["biomes"]), "biomes,",
          len(out["configured"]), "configured features,", len(out["placed"]), "placed features,", len(out["block_tags"]), "block tags")

if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(sys.argv[1], sys.argv[2])
