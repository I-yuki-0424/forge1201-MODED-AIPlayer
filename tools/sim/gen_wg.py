#!/usr/bin/env python3
"""World generation data of the noise stage and the biome sources (tools/sim/src/wg/, unit W1 of TASK-20261203-089), read from the game itself,
written to data/wg-1.21.1.json:
  noise         worldgen/noise/*.json: id -> [firstOctave, [amplitudes]]
  df            worldgen/density_function/**.json: id -> the function, verbatim
  settings      worldgen/noise_settings/*.json without surface_rule and spawn_target (other units read those): id -> settings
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

def main(jar, params):
    out = {"noise": {}, "df": {}, "settings": {}, "biome_params": {}}
    bad = []
    with zipfile.ZipFile(jar) as z:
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
                        j.pop("surface_rule", None)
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
          {k: len(v) for k, v in out["biome_params"].items()}, "biome entries")

if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(sys.argv[1], sys.argv[2])
