"""The learned circuit classifier (docs/proposed/CIRCUIT-CLASSES-v1.md section 6, TASK-20261205-091).

A few-shot graph classifier: every functional block of a blueprint (an "anchor": not a stand-in kind) is described by the rooted paths of
length 1..3 through its 6-neighbours, each step labelled by the direction relative to the block it leaves (up, down, front, back, side; a
block without a horizontal facing has only "h"). Horizontal facings and axes are dropped from the node labels, so the features are the same
under the 8 horizontal symmetries the exact matcher tries. A target anchor scores against a sample anchor of the same kind by weighted
containment: the share of the sample anchor's path features (weighted by their rarity in a background of blueprints that are not storage
systems, the learned part) that the target anchor also has. Extra blocks around a target unit add features and cost nothing; a missing or
different part removes them. A cluster of anchors scoring at least the threshold is a unit of the class when it holds most of the sample's
kinds of parts; everything else is "unknown".

Pure standard library; the input is `aipbot circuits cells` (Rust, where the stand-in rules live).
"""
import json
import math
import re
import sys
from collections import Counter, defaultdict

DIRS = [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)]
FACING = {"north": (0, 0, -1), "south": (0, 0, 1), "east": (1, 0, 0), "west": (-1, 0, 0)}
FILLER = re.compile(r"^any_")
DEPTH = 3


def node(token, slots):
    """(label without horizontal orientation, horizontal facing vector or None)."""
    m = re.search(r"facing=(north|south|east|west)", token)
    f = FACING[m.group(1)] if m else None
    label = re.sub(r"facing=(north|south|east|west)", "facing=h", token)
    label = re.sub(r"axis=(x|z)", "axis=h", label)
    # contents are not identity: blueprints hold a sorter's filter in some of its hoppers and not in others (the exact matcher ignores them
    # too); what a container must hold is a class rule (section 4)
    return label, f


def rel(f, d):
    if d[1] > 0:
        return "U"
    if d[1] < 0:
        return "D"
    if f is None:
        return "h"
    if d == f:
        return "F"
    if d == (-f[0], -f[1], -f[2]):
        return "B"
    return "S"


class Graph:
    def __init__(self, cells):
        self.n = {}
        self.alt = {}  # shared blocks: the stand-in kinds a block also is (an observer is also a neighbour's solid block)
        for x, y, z, tok, slots, *rest in cells:
            p = (int(x), int(y), int(z))
            self.n[p] = node(tok, slots)
            if len(rest) > 1 and rest[1]:
                self.alt[p] = tuple(rest[1])

    def anchors(self):
        return [p for p, (l, _) in self.n.items() if not FILLER.match(l)]

    def features(self, p, depth=DEPTH):
        """Rooted path features of the block at p. A shared block is stepped into as itself and as each stand-in kind it also is."""
        out = set()
        root, f0 = self.n[p]
        out.add(root)
        stack = [(p, root, {p}, 0, f0)]
        while stack:
            q, path, seen, k, f = stack.pop()
            if k == depth:
                continue
            for d in DIRS:
                r = (q[0] + d[0], q[1] + d[1], q[2] + d[2])
                if r in seen or r not in self.n:
                    continue
                for lab, fr in (self.n[r], *((a, None) for a in self.alt.get(r, ()))):
                    s = f"{path}>{rel(f, d)}>{lab}"
                    out.add(s)
                    stack.append((r, s, seen | {r}, k + 1, fr))
        return out


def read(path):
    with open(path) as fh:
        return [json.loads(l) for l in fh if l.strip()]


class Model:
    """Per sample its anchors (kind, path features, weight); weights from the background's document frequency (rare = telling)."""

    def __init__(self, samples, background):
        self.df = Counter()
        self.nbg = 0
        for g in background:
            for a in g.anchors():
                self.df.update(g.features(a))
                self.nbg += 1
        self.samples = []  # [(label, extent, [(kind, features, weight sum, position)])]
        self.cells = []  # per sample: every cell's position (to cut a placement's box out of a target)
        for label, g in samples:
            ps = []
            for a in g.anchors():
                fs = g.features(a)
                ps.append((g.n[a][0], fs, sum(self.w(f) for f in fs), a))
            ps.sort(key=lambda p: -p[2])
            # the primary part: the most telling anchor whose kind occurs once in the sample, so one centre per occurrence of the unit
            once = Counter(p[0] for p in ps)
            first = next((i for i, p in enumerate(ps) if once[p[0]] == 1), 0)
            ps.insert(0, ps.pop(first))
            ext = max(max(p[i] for p in g.n) - min(p[i] for p in g.n) for i in range(3))
            self.samples.append((label, ext, ps))
            self.cells.append(list(g.n))

    def w(self, f):
        return math.log((self.nbg + 1) / (self.df.get(f, 0) + 1)) + 1.0


SYM = [(t, m) for m in (False, True) for t in range(4)]


def sym(d, t, m):
    """One of the 8 horizontal symmetries applied to an offset: mirror x, then t quarter turns (x, z) -> (-z, x)."""
    x, y, z = d
    if m:
        x = -x
    for _ in range(t):
        x, z = -z, x
    return (x, y, z)


def unit_scores(model, g, floor=0.3, keys=3, cut=0.3):
    """Per sample: [(centre, score, primary)]. A placement puts one of the sample's `keys` most telling anchors (distinct kinds) on a
    target anchor of its kind that contains at least `floor` of its paths, under one of the 8 symmetries; its score is the weighted share
    of the sample's anchors whose own position in that placement holds an anchor of their kind, each counted by its containment. The
    best placement per centre is kept; `primary` marks centres of the sample's primary part (one per occurrence of a unit, counted).
    Placements whose kinds alone cannot reach `cut` are skipped. 1.0 = every part in place with all its rooted paths."""
    feats = {}

    def fe(t):
        if t not in feats:
            feats[t] = g.features(t)
        return feats[t]

    by_kind = defaultdict(list)
    for p in g.anchors():
        by_kind[g.n[p][0]].append(p)
    out = []
    for label, ext, ps in model.samples:
        total = sum(p[2] for p in ps)
        key_ix, kinds = [], set()
        for i, p in enumerate(ps):
            if p[0] not in kinds and len(key_ix) < keys:
                kinds.add(p[0])
                key_ix.append(i)
        cache = {}

        def contain(i, t):
            if (i, t) not in cache:
                kind, pf, tot, _ = ps[i]
                cache[(i, t)] = sum(model.w(f) for f in pf & fe(t)) / tot
            return cache[(i, t)]

        best = {}  # target position of the primary anchor (or of the key it was placed by) -> (score, primary)
        for k in key_ix:
            kk, _, _, ka = ps[k]
            for t in by_kind.get(kk, ()):
                if contain(k, t) < floor:
                    continue
                for tm in SYM:
                    at = []
                    bound = 0.0
                    for kind, _, tot, a in ps:
                        d = sym((a[0] - ka[0], a[1] - ka[1], a[2] - ka[2]), *tm)
                        q = (t[0] + d[0], t[1] + d[1], t[2] + d[2])
                        hit = q in g.n and g.n[q][0] == kind
                        at.append(q if hit else None)
                        bound += tot * hit
                    if bound / total < cut:
                        continue
                    sc = sum(ps[i][2] * contain(i, q) for i, q in enumerate(at) if q is not None) / total
                    centre = at[0] or t
                    if sc > best.get(centre, (0.0, False, None))[0]:
                        best[centre] = (sc, at[0] is not None, (t, k, tm))
        out.append([(c, s, pr, pl) for c, (s, pr, pl) in best.items()])
    return out


def units(model, us, tau):
    """Centres at or above tau, clustered (within 2 blocks), each cluster with its best sample; returns (class units, best score of the
    rest = the nearest look-alike)."""
    hot = {}
    rest = 0.0
    for si, res in enumerate(us):
        for p, s, primary, *_ in res:
            if not primary:
                continue
            if s >= tau:
                if s > hot.get(p, (0, -1))[0]:
                    hot[p] = (s, si)
            else:
                rest = max(rest, s)
    seen, out = set(), []
    for p in sorted(hot):
        if p in seen:
            continue
        comp, todo = [], [p]
        seen.add(p)
        while todo:
            q = todo.pop()
            comp.append(q)
            for r in hot:
                if r not in seen and max(abs(r[i] - q[i]) for i in range(3)) <= 2:
                    seen.add(r)
                    todo.append(r)
        best = max(comp, key=lambda q: hot[q][0])
        out.append({"label": model.samples[hot[best][1]][0], "sample": hot[best][1], "centres": len(comp), "at": list(best),
                    "score": round(hot[best][0], 3)})
    return out, rest


def placement_box(model, si, placement):
    """The target cells a placement of sample si covers: its box (min, max corner)."""
    t, k, tm = placement
    ka = model.samples[si][2][k][3]
    pts = []
    for a in model.cells[si]:
        d = sym((a[0] - ka[0], a[1] - ka[1], a[2] - ka[2]), *tm)
        pts.append((t[0] + d[0], t[1] + d[1], t[2] + d[2]))
    return [min(p[i] for p in pts) for i in range(3)], [max(p[i] for p in pts) for i in range(3)]
