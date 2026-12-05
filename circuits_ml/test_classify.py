"""python3 -m unittest circuits_ml.test_classify"""
import unittest

from circuits_ml.classify import Graph, Model, unit_scores, units

TURN = {"north": "east", "east": "south", "south": "west", "west": "north"}
MIRROR = {"east": "west", "west": "east"}


def turn(cells):
    """A quarter turn about y: (x, z) -> (-z, x), facings turned with it."""
    out = []
    for x, y, z, t, s in cells:
        for a, b in TURN.items():
            if f"facing={a}" in t:
                t = t.replace(f"facing={a}", f"facing={b}")
                break
        out.append([-z, y, x, t, s])
    return out


def mirror(cells):
    out = []
    for x, y, z, t, s in cells:
        for a, b in MIRROR.items():
            if f"facing={a}" in t:
                t = t.replace(f"facing={a}", f"facing={b}")
                break
        out.append([-x, y, z, t, s])
    return out


UNIT = [
    [0, 0, 0, "hopper[facing=down]", 0],
    [0, 1, 0, "hopper[facing=south]", 5],
    [0, 1, 1, "comparator[facing=south,mode=compare]", 0],
    [0, 1, 2, "any_opaque", 0],
    [1, 1, 2, "redstone_wall_torch[facing=east]", 0],
    [0, 2, 2, "redstone_wire", 0],
]
NOISE = [[5, 0, 0, "hopper[facing=down]", 0], [5, 1, 0, "hopper[facing=down]", 0], [5, 2, 0, "any_opaque", 0]]


class Features(unittest.TestCase):
    def test_the_same_under_the_eight_symmetries(self):
        def bag(cells):
            g = Graph(cells)
            return sorted(sorted(g.features(p)) for p in g.anchors())

        base = bag(UNIT)
        c = UNIT
        for _ in range(4):
            c = turn(c)
            self.assertEqual(bag(c), base)
            self.assertEqual(bag(mirror(c)), base)

    def test_a_unit_in_a_crowd_scores_one_and_a_lookalike_less(self):
        m = Model([("sorter", Graph(UNIT))], [Graph(NOISE)])
        crowd = turn(UNIT) + [[x + 9, y, z, t, s] for x, y, z, t, s in UNIT] + [[0, 3, 2, "any_opaque", 0], [-1, 0, 0, "any_opaque", 0]]
        us = unit_scores(m, Graph(crowd))
        self.assertEqual(sorted(round(s, 6) for _, s, primary, *_ in us[0] if primary), [1.0, 1.0])
        found, rest = units(m, us, 0.9)
        self.assertEqual(len(found), 2)
        # a look-alike: the comparator turned round (it reads the torch side, not the hopper)
        alike = [c if "comparator" not in c[3] else [0, 1, 1, "comparator[facing=north,mode=compare]", 0] for c in UNIT]
        s2 = [s for _, s, _, *_ in unit_scores(m, Graph(alike))[0]]
        self.assertTrue(s2 and max(s2) < 0.9, s2)
        # the hoppers alone (no comparator, torch, wire): far below
        s3 = [s for _, s, _, *_ in unit_scores(m, Graph(UNIT[:2]))[0]]
        self.assertTrue(not s3 or max(s3) < 0.6, s3)

    def test_a_neighbour_does_not_fill_in_a_missing_part(self):
        m = Model([("sorter", Graph(UNIT))], [Graph(NOISE)])
        cut = [c for c in UNIT if "torch" not in c[3]]
        crowd = cut + [[x + 2, y, z, t, s] for x, y, z, t, s in UNIT]
        sc = {c: s for c, s, primary, *_ in unit_scores(m, Graph(crowd))[0] if primary}
        self.assertEqual(round(sc[(2, 1, 0)], 6), 1.0)
        self.assertLess(sc[(0, 1, 0)], 0.95)

    def test_a_shared_block_is_also_the_solid_block_of_its_neighbour(self):
        m = Model([("sorter", Graph(UNIT))], [Graph(NOISE)])
        # the solid block under the wire is an observer of another unit (Krebs: a shulker loader's observer)
        shared = [c if c[3] != "any_opaque" else [*c[:3], "observer[facing=north]", 0, "minecraft:observer", ["any_opaque"]] for c in UNIT]
        sc = [s for _, s, pr, *_ in unit_scores(m, Graph(shared))[0] if pr]
        self.assertEqual([round(x, 6) for x in sc], [1.0])
        plain = [c if c[3] != "any_opaque" else [*c[:3], "observer[facing=north]", 0] for c in UNIT]
        self.assertLess(max(s for _, s, pr, *_ in unit_scores(m, Graph(plain))[0] if pr), 1.0)


class Propose(unittest.TestCase):
    def test_back_undoes_mirror_then_turn(self):
        from circuits_ml.propose import back, turn_state
        for t in range(4):
            for m in (False, True):
                for f in ("north", "east", "south", "west"):
                    st = f"repeater[delay=1,facing={f}]"
                    self.assertEqual(back(turn_state(st, t, m), t, m), st, (t, m, f))


if __name__ == "__main__":
    unittest.main()
