"""Train on a label's samples, calibrate on the background, report on targets.

python3 -m circuits_ml.run --samples S.jsonl --extract X.jsonl --bg a.jsonl b.jsonl --target name=t.jsonl ... [--leave-out d02] [--out r.json]

S.jsonl is `aipbot circuits cells <label>.jsonl`; X.jsonl the label's extract (its block entities fill the slots `cells` cannot see for a
sample). The threshold is the background's best unit score plus 0.05 (at least 0.5, review round 1): a unit is called only above anything the
background, non-storage machines with hoppers, comparators and observers of their own, reaches.
"""
import argparse
import json
from collections import Counter

from circuits_ml.classify import Graph, Model, read, unit_scores, units


def load_samples(cells_path, extract_path):
    ex = read(extract_path)
    out = []
    for c, e in zip(read(cells_path), ex):
        assert c["chunk"] == e["chunk"], "cells and extract out of step"
        full = {tuple(en["at"]): len(en["items"]) for en in e["entities"]}
        cells = [[x, y, z, t, full.get((x, y, z), s)] for x, y, z, t, s, *_ in c["cells"]]
        out.append((c["label"], Graph(cells), e.get("world", ""), tuple(e["chunk"])))
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--samples", required=True)
    ap.add_argument("--extract", required=True)
    ap.add_argument("--bg", nargs="+", required=True)
    ap.add_argument("--target", nargs="*", default=[])
    ap.add_argument("--leave-out", default=None, help="designs (worlds / dimensions, comma-separated, e.g. d02,d03) left out of training")
    ap.add_argument("--drop", default="", help="samples not used at all, as design:cx,cz;... (e.g. d04:4,0)")
    ap.add_argument("--tau", type=float, default=None)
    ap.add_argument("--out")
    a = ap.parse_args()
    samples = load_samples(a.samples, a.extract)
    drop = {d.strip() for d in a.drop.split(";") if d.strip()}
    samples = [s for s in samples if f"{s[2]}:{s[3][0]},{s[3][1]}" not in drop]
    out_set = set(a.leave_out.split(",")) if a.leave_out else set()
    held = [s for s in samples if s[2] in out_set]
    if a.leave_out is not None and not held:
        raise SystemExit(f"no samples of design {a.leave_out}")
    train = [(lab, g) for lab, g, w, _ in samples if w not in out_set]
    bg = [Graph(read(p)[0]["cells"]) for p in a.bg]
    m = Model(train, bg)
    label = train[0][0]
    bgs = sorted(sc for g in bg for res in unit_scores(m, g) for _, sc, _, *_ in res) or [0.0]
    # floor 0.5: review round 1 (owner 2026-12-06, criterion "the place is right and the cut misses nothing"): 47 of 48 candidates at
    # >= 0.5 right, the wrong one at 0.562 inside the right ones' range (0.508-1.0), so no threshold separates it; the iron farms reach 0.295
    tau = a.tau if a.tau is not None else max(0.5, bgs[-1] + 0.05)
    rep = {"label": label, "train": [f"{w}:{c[0]},{c[1]}" for _, _, w, c in samples if w not in out_set], "left_out": a.leave_out, "background_centres": len(bgs),
           "background_max": round(bgs[-1], 3), "tau": round(tau, 3), "targets": {}}

    def judge(g):
        us = unit_scores(m, g)
        found, rest = units(m, us, tau)
        per = []
        for si, res in enumerate(us):
            ss = sorted((s for _, s, pr, *_ in res if pr), reverse=True)
            near = max((s for _, s, _, *_ in res), default=0.0)
            per.append({"sample": m_index[si], "centres": len(res), "at_tau": sum(s >= tau for s in ss), "best": round(ss[0], 3) if ss else 0, "best_any_centre": round(near, 3),
                        "hist": dict(sorted(Counter(round(s, 1) for s in ss).items()))})
        return {"anchors": len(g.anchors()), "class_centres": sum(p["at_tau"] for p in per), "nearest_unknown": round(rest, 3),
                "per_sample": per, "clusters": len(found), "top": sorted(found, key=lambda u: -u["score"])[:8]}

    m_index = rep["train"]
    if a.leave_out is not None:
        rep["left_out_self"] = {f"{w}:{c[0]},{c[1]}": judge(g) for _, g, w, c in held}
    for t in a.target:
        name, path = t.split("=", 1)
        rep["targets"][name] = judge(Graph(read(path)[0]["cells"]))
    s = json.dumps(rep, indent=1)
    if a.out:
        open(a.out, "w").write(s)
    print(s)


if __name__ == "__main__":
    main()
