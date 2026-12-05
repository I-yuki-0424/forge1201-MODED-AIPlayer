"""Weakly supervised structure learner for a circuit class (TASK-20261205-091, owner 2026-12-05: no more teacher samples; learn from the
blueprints themselves). The labels cost nothing:

- a hopper holding a filter (at least `--filter-slots` filled slots, the owner's sorters hold 5; SuperBulk's 4) has a sorter within
  `--radius` blocks: a positive bag of anchors, one of which (at least) is the sorter's part (multiple-instance learning);
- every anchor of a blueprint without sorters (the iron farms) is negative, and so is every anchor of a storage blueprint farther than
  `--far` from any filter hopper (otherwise "being in a storage hall" would pass for "being a sorter").

Model: logistic regression over the rooted path features of `classify.Graph` (hashed), trained by MI-LR: the first epoch spreads each bag
over its anchors, later ones take each bag's best-scoring anchor as its positive. The teacher samples are not used for training: they are
the held-out test, by genre (a fold trains on storage blueprints that do not contain that genre).

python3 -m circuits_ml.weak --train-pos a.jsonl,b.jsonl --train-neg n.jsonl --test-pos w.jsonl --test-neg n2.jsonl,n3.jsonl
       --samples S.jsonl --extract X.jsonl [--out r.json]
"""
import argparse
import json
import math
import random
import zlib
from collections import defaultdict

from circuits_ml.classify import Graph, read

BITS = 20


def hashed(fs):
    return sorted({zlib.crc32(f.encode()) & ((1 << BITS) - 1) for f in fs})


def filters(cells, k):
    return [(int(c[0]), int(c[1]), int(c[2])) for c in cells if c[3].startswith("hopper") and c[4] >= k]


def near(p, q, r):
    return max(abs(p[i] - q[i]) for i in range(3)) <= r


def bags_and_far(g, fl, radius, far, rng, far_max):
    """Positive bags (anchor feature lists per filter hopper) and far negatives of one storage blueprint."""
    anchors = g.anchors()
    grid = defaultdict(list)
    for p in anchors:
        grid[(p[0] // 8, p[1] // 8, p[2] // 8)].append(p)
    cache = {}

    def feat(p):
        if p not in cache:
            cache[p] = hashed(g.features(p))
        return cache[p]

    bags = []
    for f in fl:
        k = (f[0] // 8, f[1] // 8, f[2] // 8)
        inst = [feat(q) for dx in (-1, 0, 1) for dy in (-1, 0, 1) for dz in (-1, 0, 1)
                for q in grid.get((k[0] + dx, k[1] + dy, k[2] + dz), ()) if near(q, f, radius)]
        if inst:
            bags.append(inst)
    fset = defaultdict(list)
    for f in fl:
        fset[(f[0] // far, f[1] // far, f[2] // far)].append(f)

    def is_far(p):
        k = (p[0] // far, p[1] // far, p[2] // far)
        return not any(near(p, f, far) for dx in (-1, 0, 1) for dy in (-1, 0, 1) for dz in (-1, 0, 1)
                       for f in fset.get((k[0] + dx, k[1] + dy, k[2] + dz), ()))

    cand = [p for p in anchors if is_far(p)]
    rng.shuffle(cand)
    return bags, [feat(p) for p in cand[:far_max]]


class LR:
    def __init__(self):
        self.w = [0.0] * (1 << BITS)
        self.b = 0.0

    def z(self, x):
        return self.b + sum(self.w[i] for i in x)

    def p(self, x):
        z = self.z(x)
        return 1 / (1 + math.exp(-z)) if z > -30 else 0.0

    def step(self, x, y, wt, lr, l2):
        g = (self.p(x) - y) * wt
        self.b -= lr * g
        for i in x:
            self.w[i] -= lr * (g + l2 * self.w[i])


def train(bags, negs, epochs=8, lr=0.05, l2=1e-4, seed=1):
    rng = random.Random(seed)
    m = LR()
    for ep in range(epochs):
        data = []
        npos = len(bags)
        for inst in bags:
            if ep == 0:
                data += [(x, 1, 1.0 / len(inst)) for x in inst]
            else:
                data.append((max(inst, key=m.z), 1, 1.0))
        wn = npos / max(1, len(negs))
        data += [(x, 0, wn) for x in negs]
        rng.shuffle(data)
        for x, y, wt in data:
            m.step(x, y, wt, lr, l2)
    return m


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--train-pos", required=True, help="storage blueprints (cells) with filter hoppers, comma-separated")
    ap.add_argument("--train-neg", required=True, help="blueprints without the class, comma-separated")
    ap.add_argument("--test-pos", default="", help="held-out storage blueprints")
    ap.add_argument("--test-neg", default="", help="held-out blueprints without the class")
    ap.add_argument("--samples", required=True)
    ap.add_argument("--extract", required=True)
    ap.add_argument("--filter-slots", type=int, default=4)
    ap.add_argument("--radius", type=int, default=3)
    ap.add_argument("--far", type=int, default=8)
    ap.add_argument("--far-max", type=int, default=20000)
    ap.add_argument("--out")
    a = ap.parse_args()
    rng = random.Random(7)
    split = lambda s: [x for x in s.split(",") if x]
    bags, negs = [], []
    for f in split(a.train_pos):
        c = read(f)[0]["cells"]
        b, n = bags_and_far(Graph(c), filters(c, a.filter_slots), a.radius, a.far, rng, a.far_max)
        bags += b
        negs += n
    for f in split(a.train_neg):
        g = Graph(read(f)[0]["cells"])
        negs += [hashed(g.features(p)) for p in g.anchors()]
    m = train(bags, negs)
    rep = {"train": {"bags": len(bags), "negatives": len(negs)}, "tests": {}}

    def anchors_p(g):
        return {p: m.p(hashed(g.features(p))) for p in g.anchors()}

    for f in split(a.test_neg):
        ps = list(anchors_p(Graph(read(f)[0]["cells"])).values())
        rep["tests"][f.rsplit("/", 1)[-1]] = {"kind": "no sorter", "anchors": len(ps), "max": round(max(ps), 3),
                                               "share_over_0.5": round(sum(x > 0.5 for x in ps) / len(ps), 4)}
    for f in split(a.test_pos):
        c = read(f)[0]["cells"]
        g = Graph(c)
        fl = filters(c, a.filter_slots)
        pp = anchors_p(g)
        hit = sum(any(pp[q] > 0.5 for q in pp if near(q, fh, a.radius)) for fh in fl)
        farp = [v for q, v in pp.items() if not any(near(q, fh, a.far) for fh in fl)]
        rep["tests"][f.rsplit("/", 1)[-1]] = {"kind": "storage", "filter_hoppers": len(fl), "found_within_radius": hit,
                                               "recall": round(hit / max(1, len(fl)), 3), "far_anchors": len(farp),
                                               "far_share_over_0.5": round(sum(x > 0.5 for x in farp) / max(1, len(farp)), 4)}
    ex = read(a.extract)
    for c, e in zip(read(a.samples), ex):
        g = Graph(c["cells"])
        ps = anchors_p(g)
        rep["tests"][f"{e['world']}:{e['chunk'][0]},{e['chunk'][1]}"] = {"kind": "teacher sample", "anchors": len(ps),
                                                                        "max": round(max(ps.values()), 3),
                                                                        "share_over_0.5": round(sum(x > 0.5 for x in ps.values()) / len(ps), 3)}
    s = json.dumps(rep, indent=1)
    if a.out:
        open(a.out, "w").write(s)
    print(s)


if __name__ == "__main__":
    main()
