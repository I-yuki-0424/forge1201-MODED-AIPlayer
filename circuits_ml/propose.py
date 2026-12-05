"""Candidates for the owner's review (owner 2026-12-06): the classifier, from the few teacher samples, cuts every placement of a sample that
scores at least `--low` out of the gathered blueprints; placements of one sample whose blueprint blocks at the sample's own cells are the
same (tokens, in the sample's frame) are one candidate with a count: one question per way of differing from a sample. Each candidate
goes into a chunk of a review world (one per chunk, a sign with its number, design, score and count on a barrier at the chunk's corner).
The owner leaves right ones alone and puts a netherite block into a wrong one's chunk; `collect` reads the verdicts back.

python3 -m circuits_ml.propose propose --samples S.jsonl --extract X.jsonl [--drop d04:4,0] --low 0.5 --out DIR name=cells.jsonl ...
python3 -m circuits_ml.propose filters [--per 3] [--row 6] --out DIR name=cells.jsonl ...   (round 2: around filter hoppers)
python3 -m circuits_ml.propose collect --manifest DIR/manifest.json --review review.jsonl > DIR/verdicts.jsonl
"""
import argparse
import json
import re
from collections import defaultdict

from circuits_ml.classify import Graph, Model, placement_box, read, sym, unit_scores
from circuits_ml.run import load_samples

TURN = {"north": "east", "east": "south", "south": "west", "west": "north"}
MIRROR = {"east": "west", "west": "east"}
COLS = 16  # candidates per row of chunks


def turn_state(st, t, m):
    def f(mt):
        d = mt.group(1)
        if m:
            d = MIRROR.get(d, d)
        for _ in range(t):
            d = TURN[d]
        return f"facing={d}"

    st = re.sub(r"facing=(north|east|south|west)", f, st)
    if t % 2:
        st = re.sub(r"axis=(x|z)", lambda a: "axis=" + ("z" if a.group(1) == "x" else "x"), st)
    return st


def back(tok, t, m):
    """A target token in the sample's own orientation (the inverse of mirror-then-turn)."""
    return turn_state(turn_state(tok, (4 - t) % 4, False), 0, m)


def propose(a):
    samples = load_samples(a.samples, a.extract)
    drop = {d.strip() for d in a.drop.split(";") if d.strip()}
    samples = [s for s in samples if f"{s[2]}:{s[3][0]},{s[3][1]}" not in drop]
    names = [f"{w}:{c[0]},{c[1]}" for _, _, w, c in samples]
    m = Model([(lab, g) for lab, g, _, _ in samples], [])
    groups = {}
    for spec in a.targets:
        name, path = spec.split("=", 1)
        cells = read(path)[0]["cells"]
        state = {(int(c[0]), int(c[1]), int(c[2])): c[5] for c in cells}
        token = {(int(c[0]), int(c[1]), int(c[2])): c[3] for c in cells}
        g = Graph(cells)
        boxes = {}
        for si, res in enumerate(unit_scores(m, g)):
            for _, s, _, pl in res:
                if s < a.low:
                    continue
                lo, hi = placement_box(m, si, pl)
                k = (tuple(lo), tuple(hi))
                if s > boxes.get(k, (0, None, None))[0]:
                    boxes[k] = (s, si, pl)
        for (lo, hi), (s, si, pl) in boxes.items():
            cells_in = [((x, y, z), state[(x, y, z)]) for x in range(lo[0], hi[0] + 1) for y in range(lo[1], hi[1] + 1)
                        for z in range(lo[2], hi[2] + 1) if (x, y, z) in state]
            # one question per way of differing from the sample: what the blueprint holds at the sample's own cells, in its frame
            t, k, tm = pl
            ka = m.samples[si][2][k][3]
            seen = []
            for c in m.cells[si]:
                d = sym((c[0] - ka[0], c[1] - ka[1], c[2] - ka[2]), *tm)
                q = (t[0] + d[0], t[1] + d[1], t[2] + d[2])
                seen.append((c, back(token[q], *tm) if q in token else "air"))
            key = (si, tuple(sorted(seen)))
            gr = groups.setdefault(key, {"count": 0, "score": 0.0, "sample": names[si], "where": [], "cells": cells_in, "lo": lo})
            gr["count"] += 1
            if s > gr["score"]:
                gr.update(score=s, sample=names[si], cells=cells_in, lo=lo)
            if len(gr["where"]) < 5:
                gr["where"].append([name, list(lo), list(hi)])
    ranked = sorted(groups.values(), key=lambda g: (-g["score"], -g["count"]))
    cmds, manifest = [], []
    for i, gr in enumerate(ranked):
        cx, cz = 2 + i % COLS, 2 + i // COLS
        bx, bz = cx * 16, cz * 16
        cmds.append(f"forceload add {bx} {bz}")
        lo = gr["lo"]
        for (x, y, z), st in gr["cells"]:
            cmds.append(f"setblock {bx + 3 + x - lo[0]} {64 + y - lo[1]} {bz + 3 + z - lo[2]} {st}")
        lines = [f"#{i + 1} {gr['sample']}", f"score {gr['score']:.2f}", f"x{gr['count']}", gr["where"][0][0][:15]]
        msgs = ",".join(json.dumps(json.dumps(t)) for t in lines)
        cmds.append(f"setblock {bx} 63 {bz} minecraft:barrier")
        cmds.append(f"setblock {bx} 64 {bz} minecraft:oak_sign[rotation=8]{{front_text:{{messages:[{msgs}]}}}}")
        cmds.append(f"forceload remove {bx} {bz}")
        manifest.append({"id": i + 1, "chunk": [cx, cz], "sample": gr["sample"], "score": round(gr["score"], 3), "count": gr["count"],
                         "blocks": len(gr["cells"]), "where": gr["where"]})
    open(f"{a.out}/review.cmds", "w").write("\n".join(cmds) + "\n")
    json.dump(manifest, open(f"{a.out}/manifest.json", "w"), indent=1)
    by = defaultdict(int)
    for c in manifest:
        by[c["sample"].split(":")[0]] += 1
    print(json.dumps({"candidates": len(manifest), "placements": sum(c["count"] for c in manifest), "by_design": dict(sorted(by.items())),
                      "score_bands": {b: sum(1 for c in manifest if b <= c["score"] < b + 0.1) for b in (0.5, 0.6, 0.7, 0.8, 0.9)} | {
                          "1.0": sum(1 for c in manifest if c["score"] >= 0.999)}}))


def around_filters(a):
    """Round 2 (owner 2026-12-06): for designs no sample covers, one question per location: is there a sorter around this filter hopper
    (>= `--slots` filled slots)? The cut is the box of `--radius` around it (the owner's criterion: the place is right and the cut misses
    nothing); neighbourhoods equal within `--group-radius` (tokens, positions; facings dropped) are one candidate; at most `--per` per
    blueprint, the most repeated first. Placed in rows from chunk z `--row`; the filter hopper sits at the box centre, the sign says so."""
    cand = []
    for spec in a.targets:
        name, path = spec.split("=", 1)
        cells = read(path)[0]["cells"]
        state = {(int(c[0]), int(c[1]), int(c[2])): c[5] for c in cells}
        g = Graph(cells)
        groups = {}
        for c in cells:
            if not (c[3].startswith("hopper") and c[4] >= a.slots):
                continue
            f = (int(c[0]), int(c[1]), int(c[2]))
            r = a.group_radius
            key = tuple(sorted(((dx, dy, dz), g.n[q][0]) for dx in range(-r, r + 1) for dy in range(-r, r + 1) for dz in range(-r, r + 1)
                               if (q := (f[0] + dx, f[1] + dy, f[2] + dz)) in g.n))
            gr = groups.setdefault(key, {"count": 0, "at": f})
            gr["count"] += 1
        for gr in sorted(groups.values(), key=lambda x: -x["count"])[:a.per]:
            f, r = gr["at"], a.radius
            box = [((x, y, z), state[(x, y, z)]) for x in range(f[0] - r, f[0] + r + 1) for y in range(f[1] - r, f[1] + r + 1)
                   for z in range(f[2] - r, f[2] + r + 1) if (x, y, z) in state]
            cand.append({"blueprint": name, "filter_at": list(f), "count": gr["count"], "groups_in_blueprint": len(groups), "cells": box})
    cmds, manifest = [], []
    for i, cd in enumerate(cand):
        cx, cz = 2 + i % COLS, a.row + i // COLS
        bx, bz = cx * 16, cz * 16
        f, r = cd["filter_at"], a.radius
        cmds.append(f"forceload add {bx} {bz}")
        for (x, y, z), st in cd["cells"]:
            cmds.append(f"setblock {bx + 4 + x - f[0]} {64 + y - f[1]} {bz + 4 + z - f[2]} {st}")
        lines = [f"F{i + 1} filter@centre", f"{bx + 4} {64} {bz + 4}", f"x{cd['count']} of {cd['groups_in_blueprint']}", cd["blueprint"][:15]]
        msgs = ",".join(json.dumps(json.dumps(t)) for t in lines)
        cmds.append(f"setblock {bx} 63 {bz} minecraft:barrier")
        cmds.append(f"setblock {bx} 64 {bz} minecraft:oak_sign[rotation=8]{{front_text:{{messages:[{msgs}]}}}}")
        cmds.append(f"forceload remove {bx} {bz}")
        manifest.append({"id": f"F{i + 1}", "chunk": [cx, cz], "blueprint": cd["blueprint"], "filter_at": f, "count": cd["count"],
                         "blocks": len(cd["cells"]), "where": [[cd["blueprint"], f, f]], "sample": "filter", "score": None})
    open(f"{a.out}/review.cmds", "w").write("\n".join(cmds) + "\n")
    json.dump(manifest, open(f"{a.out}/manifest.json", "w"), indent=1)
    print(json.dumps({"candidates": len(manifest), "blueprints": len({m['blueprint'] for m in manifest})}))


def collect(a):
    manifest = json.load(open(a.manifest))
    chunks = defaultdict(list)
    for l in open(a.review):
        if l.strip():
            j = json.loads(l)
            chunks[tuple(j["chunk"])] += [b[3] for b in j["blocks"]]
    for c in manifest:
        blocks = chunks.get(tuple(c["chunk"]), [])
        wrong = any("netherite_block" in b for b in blocks)
        verdict = "wrong" if wrong else ("right" if any("sign" not in b for b in blocks) else "empty")
        print(json.dumps({**c, "verdict": verdict}))


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("propose")
    p.add_argument("--samples", required=True)
    p.add_argument("--extract", required=True)
    p.add_argument("--drop", default="")
    p.add_argument("--low", type=float, default=0.5)
    p.add_argument("--out", required=True)
    p.add_argument("targets", nargs="+")
    f = sub.add_parser("filters")
    f.add_argument("--slots", type=int, default=4)
    f.add_argument("--radius", type=int, default=3)
    f.add_argument("--group-radius", type=int, default=2)
    f.add_argument("--per", type=int, default=3)
    f.add_argument("--row", type=int, default=6, help="first chunk z of the rows")
    f.add_argument("--out", required=True)
    f.add_argument("targets", nargs="+")
    c = sub.add_parser("collect")
    c.add_argument("--manifest", required=True)
    c.add_argument("--review", required=True)
    a = ap.parse_args()
    {"propose": propose, "filters": around_filters, "collect": collect}[a.cmd](a)


if __name__ == "__main__":
    main()
