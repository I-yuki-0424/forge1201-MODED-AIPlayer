"""Candidate units of a blueprint for the owner to label (TASK-20261205-091): the most frequent distinct neighbourhoods around a kind of
anchor (default: hoppers holding items, i.e. filter hoppers), each with how often it repeats, and the RCON commands that place each one in a chunk of its own (chunks 2..N along x at z chunk 0, base y 60) of a label world.

python3 -m circuits_ml.review --cells T.jsonl [--height 6 --width 6] [--top 8] [--kind hopper --items] --commands out.txt > summary.json
One unit per anchor not yet covered (lowest first): the 1-wide slice through it across the axis the unit repeats along; its anchors are
covered by it. Slices that are equal under the 8 symmetries count as repeats of one design.
"""
import argparse
import json
from collections import Counter

from circuits_ml.classify import Graph, read

SYM = [(t, m) for m in (False, True) for t in range(4)]


def tf(p, t, m):
    x, y, z = p
    if m:
        x = -x
    for _ in range(t):
        x, z = -z, x
    return (x, y, z)


def tiling_axis(g, p, r=3):
    """The horizontal axis along which the unit at p repeats (x or z): the one whose shifted neighbourhood agrees most."""
    best = None
    for a in (0, 2):
        e = [0, 0, 0]
        e[a] = 1
        same = 0
        for dx in range(-r, r + 1):
            for dy in range(-r, r + 1):
                for dz in range(-r, r + 1):
                    q = (p[0] + dx, p[1] + dy, p[2] + dz)
                    q2 = (q[0] + e[0], q[1] + e[1], q[2] + e[2])
                    same += q in g.n and q2 in g.n and g.n[q][0] == g.n[q2][0]
        if best is None or same > best[0]:
            best = (same, a)
    return best[1]


def slice_of(g, p, a, h, w):
    """The cells of the 1-wide slice through p across the tiling axis a: y within -h..h, the other horizontal axis within -w..w."""
    b = 2 - a
    out = []
    for dy in range(-h, h + 1):
        for db in range(-w, w + 1):
            q = list(p)
            q[1] += dy
            q[b] += db
            q = tuple(q)
            if q in g.n:
                out.append(q)
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cells", required=True)
    ap.add_argument("--height", type=int, default=6, help="slice half height")
    ap.add_argument("--width", type=int, default=6, help="slice half width")
    ap.add_argument("--top", type=int, default=8)
    ap.add_argument("--kind", default="hopper")
    ap.add_argument("--items", action="store_true", help="only anchors holding items")
    ap.add_argument("--commands")
    a = ap.parse_args()
    cells = read(a.cells)[0]["cells"]
    state = {(c[0], c[1], c[2]): c[5] for c in cells}
    slots = {(c[0], c[1], c[2]): c[4] for c in cells}
    g = Graph(cells)
    anchors = sorted((p for p, (l, _) in g.n.items() if l.startswith(a.kind) and (not a.items or slots[p])), key=lambda p: (p[1], p[0], p[2]))
    covered, sigs, where = set(), Counter(), {}
    for p in anchors:
        if p in covered:
            continue
        ax = tiling_axis(g, p)
        sl = slice_of(g, p, ax, a.height, a.width)
        covered.update(q for q in sl if q in set(anchors))
        rel = [(q[0] - p[0], q[1] - p[1], q[2] - p[2]) for q in sl]
        sig = min(tuple(sorted((tf(d, t, m), g.n[(p[0] + d[0], p[1] + d[1], p[2] + d[2])][0]) for d in rel)) for t, m in SYM)
        sigs[sig] += 1
        where.setdefault(sig, (p, sl))
    out, cmds = [], []
    for i, (sig, n) in enumerate(sigs.most_common(a.top)):
        p, sl = where[sig]
        cx = 16 * (2 + i)
        lo = [min(q[k] for q in sl) for k in range(3)]
        cmds.append(f"forceload add {cx} 0")
        for q in sl:
            cmds.append(f"setblock {cx + 2 + q[0] - lo[0]} {60 + q[1] - lo[1]} {2 + q[2] - lo[2]} {state[q]}")
        cmds.append(f"forceload remove {cx} 0")
        out.append({"rank": i + 1, "repeats": n, "example_at": list(p), "chunk": [2 + i, 0], "blocks": len(sl),
                    "box_in_blueprint": [lo, [max(q[k] for q in sl) for k in range(3)]]})
    if a.commands:
        open(a.commands, "w").write("\n".join(cmds) + "\n")
    print(json.dumps({"anchors_seen": len(anchors), "units": sum(sigs.values()), "distinct": len(sigs), "top": out}))


if __name__ == "__main__":
    main()
