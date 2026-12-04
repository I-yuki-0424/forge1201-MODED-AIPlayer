#!/usr/bin/env python3
"""Compare one chunk of a saved Anvil region file with an oracle stage dump (docs/proposed/fabric-engine/wg-oracle.md).

    python3 scripts/wg/region_compare.py REGION_DIR CX CZ ORACLE_DIR [STAGE...]

Prints, per stage, the number of block positions that differ and the most common differences (saved -> oracle). Standard library only.
"""
import collections
import gzip
import json
import os
import struct
import sys
import zlib


def nbt(buf, i=0):
    """Parse one named tag at i (the root compound); returns (value, next index)."""
    t = buf[i]
    n = struct.unpack_from(">H", buf, i + 1)[0]
    return payload(buf, t, i + 3 + n)


def payload(b, t, i):
    if t == 1: return struct.unpack_from(">b", b, i)[0], i + 1
    if t == 2: return struct.unpack_from(">h", b, i)[0], i + 2
    if t == 3: return struct.unpack_from(">i", b, i)[0], i + 4
    if t == 4: return struct.unpack_from(">q", b, i)[0], i + 8
    if t == 5: return struct.unpack_from(">f", b, i)[0], i + 4
    if t == 6: return struct.unpack_from(">d", b, i)[0], i + 8
    if t == 7:
        n = struct.unpack_from(">i", b, i)[0]; return b[i + 4:i + 4 + n], i + 4 + n
    if t == 8:
        n = struct.unpack_from(">H", b, i)[0]; return b[i + 2:i + 2 + n].decode("utf-8", "replace"), i + 2 + n
    if t == 9:
        et, n = b[i], struct.unpack_from(">i", b, i + 1)[0]; i += 5; out = []
        for _ in range(n):
            v, i = payload(b, et, i); out.append(v)
        return out, i
    if t == 10:
        out = {}
        while b[i] != 0:
            et = b[i]; n = struct.unpack_from(">H", b, i + 1)[0]; name = b[i + 3:i + 3 + n].decode("utf-8", "replace")
            out[name], i = payload(b, et, i + 3 + n)
        return out, i + 1
    if t == 11:
        n = struct.unpack_from(">i", b, i)[0]; return list(struct.unpack_from(f">{n}i", b, i + 4)), i + 4 + 4 * n
    if t == 12:
        n = struct.unpack_from(">i", b, i)[0]; return list(struct.unpack_from(f">{n}q", b, i + 4)), i + 4 + 8 * n
    raise ValueError(f"tag {t}")


def read_chunk(region_dir, cx, cz):
    path = os.path.join(region_dir, f"r.{cx >> 5}.{cz >> 5}.mca")
    with open(path, "rb") as f:
        data = f.read()
    k = (cx & 31) + (cz & 31) * 32
    loc = struct.unpack_from(">I", data, 4 * k)[0]
    off = (loc >> 8) * 4096
    if off == 0: raise SystemExit(f"chunk {cx},{cz} not in {path}")
    n, comp = struct.unpack_from(">IB", data, off)
    raw = data[off + 5:off + 4 + n]
    raw = zlib.decompress(raw) if comp == 2 else gzip.decompress(raw) if comp == 1 else raw
    return nbt(raw)[0]


def state_name(e):
    props = e.get("Properties") or {}
    s = e["Name"]
    return s + ("[" + ",".join(f"{k}={props[k]}" for k in sorted(props)) + "]" if props else "")


def saved_blocks(chunk):
    """{section y: 4096 state names} from the saved chunk."""
    out = {}
    for sec in chunk.get("sections", []):
        bs = sec.get("block_states")
        if not bs: continue
        pal = [state_name(e) for e in bs["palette"]]
        if len(pal) == 1:
            out[sec["Y"]] = [pal[0]] * 4096; continue
        bits = max(4, (len(pal) - 1).bit_length()); per = 64 // bits; mask = (1 << bits) - 1
        vals = []
        for word in bs["data"]:
            w = word & 0xFFFFFFFFFFFFFFFF
            for j in range(per):
                vals.append((w >> (j * bits)) & mask)
        out[sec["Y"]] = [pal[v] for v in vals[:4096]]
    return out


def saved_biomes(chunk):
    """{section y: 64 biome names}, index (qy*4 + qz)*4 + qx, as the oracle writes them."""
    out = {}
    for sec in chunk.get("sections", []):
        bi = sec.get("biomes")
        if not bi: continue
        pal = bi["palette"]
        if len(pal) == 1:
            out[sec["Y"]] = [pal[0]] * 64; continue
        bits = (len(pal) - 1).bit_length(); per = 64 // bits; mask = (1 << bits) - 1; vals = []
        for word in bi["data"]:
            w = word & 0xFFFFFFFFFFFFFFFF
            vals += [(w >> (j * bits)) & mask for j in range(per)]
        out[sec["Y"]] = [pal[v] for v in vals[:64]]
    return out


def compare_biomes(chunk, d):
    sb = saved_biomes(chunk); y0 = d["minY"] >> 4; n = same = 0
    for i, k in enumerate(d["biomes"]):
        sy = y0 + i // 64
        if sy not in sb: continue
        n += 1; same += sb[sy][i % 64] == d["biomePalette"][k]
    return same, n


def compare_structures(chunk, cx, cz, structures):
    """Starts of this chunk and the chunk's references, saved vs oracle (structures.json)."""
    mine = structures.get(f"{cx}_{cz}", [])
    st = chunk.get("structures", {})
    saved_refs = set()
    for sid, longs in st.get("References", {}).items():
        for l in longs:
            l &= 0xFFFFFFFFFFFFFFFF
            x, z = l & 0xFFFFFFFF, l >> 32
            saved_refs.add((sid, x - (1 << 32) if x >= 1 << 31 else x, z - (1 << 32) if z >= 1 << 31 else z))
    oracle_refs = set((e["structure"], e["start"][0], e["start"][1]) for e in mine)
    saved_starts = {sid: v for sid, v in st.get("starts", {}).items() if v.get("id") != "INVALID"}
    own = [e for e in mine if e["start"] == [cx, cz]]
    ok_starts = 0
    for e in own:
        v = saved_starts.get(e["structure"])
        if v and [c["BB"] for c in v["Children"]] == [p["box"] for p in e["pieces"]] and \
                [c["id"] for c in v["Children"]] == [p["type"] for p in e["pieces"]]:
            ok_starts += 1
    return saved_refs, oracle_refs, len(saved_starts), len(own), ok_starts


def oracle_blocks(path):
    d = json.load(open(path))
    sorted_props = []
    for s in d["palette"]:
        if "[" in s:
            name, rest = s[:-1].split("[", 1)
            s = name + "[" + ",".join(sorted(rest.split(","))) + "]"
        sorted_props.append(s)
    out, y0 = {}, d["minY"] >> 4
    for i, sec in enumerate(d["sections"]):
        out[y0 + i] = [sorted_props[sec]] * 4096 if isinstance(sec, int) else [sorted_props[v] for v in sec]
    return out, d


def main():
    if len(sys.argv) < 5: raise SystemExit(__doc__)
    region, cx, cz, odir = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]
    stages = sys.argv[5:] or ["full", "post"]
    chunk = read_chunk(region, cx, cz)
    saved = saved_blocks(chunk)
    print(f"saved chunk {cx},{cz}: DataVersion {chunk.get('DataVersion')}, Status {chunk.get('Status')}, InhabitedTime {chunk.get('InhabitedTime')}, "
          f"LastUpdate {chunk.get('LastUpdate')}, sections {len(saved)}, block entities {len(chunk.get('block_entities', []))}")
    _, d0 = oracle_blocks(os.path.join(odir, stages[0], f"{cx}_{cz}.json"))
    same, n = compare_biomes(chunk, d0)
    print(f"  biomes: {same}/{n} quart cells equal")
    sp = os.path.join(odir, "structures.json")
    if os.path.exists(sp):
        sr, orf, ns, no, ok = compare_structures(chunk, cx, cz, json.load(open(sp)))
        print(f"  structure references: saved {len(sr)}, oracle {len(orf)}, equal sets {sr == orf}; starts in the chunk: saved {ns}, oracle {no}, "
              f"pieces (type + box) equal {ok}/{no}")
        if sr != orf: print(f"    only saved {sorted(sr - orf)}  only oracle {sorted(orf - sr)}")
    for st in stages:
        ob, d = oracle_blocks(os.path.join(odir, st, f"{cx}_{cz}.json"))
        diff = collections.Counter(); total = 0; where = []
        for sy in sorted(set(saved) | set(ob)):
            a, b = saved.get(sy), ob.get(sy)
            if a is None or b is None:
                print(f"  {st}: section {sy} only in {'oracle' if a is None else 'saved'}"); continue
            for i in range(4096):
                total += 1
                if a[i] != b[i]:
                    diff[(a[i], b[i])] += 1
                    if len(where) < 10: where.append((cx * 16 + (i & 15), sy * 16 + (i >> 8), cz * 16 + ((i >> 4) & 15)))
        n = sum(diff.values())
        print(f"  {st}: {total - n}/{total} positions equal, {n} differ")
        for (a, b), c in diff.most_common(12): print(f"    {c:6d}  saved {a}  oracle {b}")
        if where: print(f"    first positions: {where}")


if __name__ == "__main__":
    main()
