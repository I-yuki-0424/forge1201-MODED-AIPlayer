"""The structure learner trained on the owner's review verdicts (TASK-20261205-091, 2026-12-06): every reviewed candidate is a bag of
anchors at a location of a blueprint, labelled by the owner (right = a sorter is there, wrong = none). Multiple-instance logistic
regression over the hashed rooted path features (`weak.py`): a right bag's best anchor is positive, every anchor of a wrong bag is
negative, and so is a sample of anchors of blueprints that hold no sorter (iron farms, other circuits). Evaluation leaves one blueprint
out at a time: its bags are scored (bag score = its best anchor) by a model that never saw that blueprint.

python3 -m circuits_ml.learn --round DIR1 --round DIR2 [--neg cells.jsonl ...] [--out r.json]
A round directory holds manifest.json, verdicts.jsonl and cells/<blueprint>.jsonl; verdicts with a diamond block (the owner's mark for a
candidate damaged by a version mismatch) are left out.
"""
import argparse
import json
import random
from collections import defaultdict

from circuits_ml.classify import Graph, read
from circuits_ml.weak import hashed, train


def bags_of(rounds, radius):
    """[(blueprint, label, [feature lists])], one per reviewed placement."""
    graphs, feats, out = {}, {}, []

    def graph(d, bp):
        if (d, bp) not in graphs:
            graphs[(d, bp)] = Graph(read(f"{d}/cells/{bp}.jsonl")[0]["cells"])
        return graphs[(d, bp)]

    def f(d, bp, p):
        k = (d, bp, p)
        if k not in feats:
            feats[k] = hashed(graph(d, bp).features(p))
        return feats[k]

    for d in rounds:
        for l in open(f"{d}/verdicts.jsonl"):
            v = json.loads(l)
            if v.get("diamond") or v["verdict"] not in ("right", "wrong"):
                continue
            y = 1 if v["verdict"] == "right" else 0
            for bp, lo, hi in v["where"]:
                g = graph(d, bp)
                if v.get("filter_at"):  # round 2: the box around the filter hopper
                    c = v["filter_at"]
                    lo, hi = [c[i] - radius for i in range(3)], [c[i] + radius for i in range(3)]
                inst = [f(d, bp, p) for p in g.anchors() if all(lo[i] <= p[i] <= hi[i] for i in range(3))]
                if inst:
                    out.append((bp, y, inst, v["id"]))
    return out


def train_bags(bags, negs, epochs=8, seed=1):
    """MI-LR with labelled bags: weak.train takes positive bags and negative instances."""
    pos = [inst for _, y, inst, _ in bags if y == 1]
    neg = [x for _, y, inst, _ in bags if y == 0 for x in inst] + negs
    return train(pos, neg, epochs=epochs, seed=seed)


def auc(scores):
    """scores: [(score, label)] -> ROC AUC (ties count half)."""
    pos = [s for s, y in scores if y == 1]
    neg = [s for s, y in scores if y == 0]
    if not pos or not neg:
        return None
    return sum((p > n) + 0.5 * (p == n) for p in pos for n in neg) / (len(pos) * len(neg))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--round", action="append", required=True)
    ap.add_argument("--neg", nargs="*", default=[], help="blueprints without any sorter (cells)")
    ap.add_argument("--neg-max", type=int, default=3000, help="anchors sampled per negative blueprint")
    ap.add_argument("--radius", type=int, default=3)
    ap.add_argument("--out")
    a = ap.parse_args()
    rng = random.Random(3)
    bags = bags_of(a.round, a.radius)
    negs = {}
    for p in a.neg:
        g = Graph(read(p)[0]["cells"])
        an = g.anchors()
        rng.shuffle(an)
        negs[p.rsplit("/", 1)[-1][:-6]] = [hashed(g.features(q)) for q in an[: a.neg_max]]
    by_bp = defaultdict(list)
    for b in bags:
        by_bp[b[0]].append(b)
    scored, per = [], {}
    for bp, held in sorted(by_bp.items()):
        m = train_bags([b for b in bags if b[0] != bp], [x for v in negs.values() for x in v])
        res = [(max(m.p(x) for x in inst), y, i) for _, y, inst, i in held]
        scored += [(s, y) for s, y, _ in res]
        per[bp] = [{"id": i, "label": y, "score": round(s, 3)} for s, y, i in res]
    neg_held = {}
    for name in negs:  # each no-sorter blueprint held out in turn: its share of anchors over 0.5
        m = train_bags(bags, [x for k, v in negs.items() if k != name for x in v])
        ps = [m.p(x) for x in negs[name]]
        neg_held[name] = {"max": round(max(ps), 3), "share_over_0.5": round(sum(p > 0.5 for p in ps) / len(ps), 4)}
    acc = sum((s > 0.5) == (y == 1) for s, y in scored) / len(scored)
    tp = sum(s > 0.5 and y == 1 for s, y in scored)
    rep = {"bags": len(bags), "right": sum(b[1] for b in bags), "wrong": sum(1 - b[1] for b in bags), "blueprints": len(by_bp),
           "leave_one_blueprint_out": {"auc": auc(scored), "accuracy_at_0.5": round(acc, 3),
                                       "recall_right": round(tp / max(1, sum(y for _, y in scored)), 3),
                                       "false_right": sum(s > 0.5 and y == 0 for s, y in scored)},
           "held_out_no_sorter_blueprints": neg_held, "per_blueprint": per}
    s = json.dumps(rep, indent=1)
    if a.out:
        open(a.out, "w").write(s)
    print(s)


if __name__ == "__main__":
    main()
