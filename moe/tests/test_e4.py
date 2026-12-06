"""Efficiency unit E4 (TASK-20261206-093): the rewritten functions of moe against the implementation they replaced (copied below), same inputs."""
import unittest

import jax
import jax.numpy as jnp
import numpy as np

from moe import catalog, features, policy
from moe.features import CMDS, GRID_LAYERS, K, M, N_CAT, N_CMD, N_REASON, NG, T, TGT


class OldFeaturizer(features.Featurizer):
    """targets, ctx and cands as they were."""

    @staticmethod
    def targets(o, rel, anon=False):
        """The T nearest scanned cells of the groups in `rel` (indices into GROUPS) as rows [dx, dy, dz, dist, present, group one-hot], nearest first, and the group of the nearest.
        Only what the router called relevant is shown: the expert cannot see (or be distracted by) the other groups.
        `anon` (the skill experts): the group one-hot is left out, so a movement expert trained on waypoints walks to ore or a tree the same way."""
        out = np.zeros((T, TGT), dtype=np.float32)
        sc = o.get("scan")
        if not rel or sc is None:
            return out, None
        sc = np.asarray(sc, dtype=np.float32).reshape(NG, M, 5)
        rows = sorted(((sc[g, m, 3], g, m) for g in rel for m in range(M) if sc[g, m, 4] > 0), key=lambda r: r[0])[:T]
        for i, (_, g, m) in enumerate(rows):
            out[i, :5] = sc[g, m]
            if not anon:
                out[i, 5 + g] = 1.0
        return out, (rows[0][1] if rows else None)

    def ctx(self, o, rel=(), anon=False):
        tg, _ = self.targets(o, rel, anon)
        relv = np.zeros(NG, dtype=np.float32)
        for g in () if anon else rel:
            relv[g] = 1.0
        inv = np.zeros(self.n_core + 1, dtype=np.float32)
        logs = planks = 0
        for i, n in self.inventory(o).items():
            inv[self.core_of[i]] += n
            logs += n if self.is_log[i] else 0
            planks += n if self.is_planks[i] else 0
        inv = np.minimum(inv / 64.0, 1.0)
        tot = np.minimum(np.array([logs, planks], dtype=np.float32) / 64.0, 1.0)
        grid = np.asarray(o["grid"], dtype=np.int64).reshape(GRID_LAYERS, -1)
        hist = np.zeros((GRID_LAYERS, N_CAT), dtype=np.float32)
        for l in range(GRID_LAYERS):
            hist[l] = np.bincount(np.clip(grid[l], 0, N_CAT - 1), minlength=N_CAT)[:N_CAT] / max(grid.shape[1], 1)
        vc = np.asarray(o["view_cat"], dtype=np.int64)
        vd = np.asarray(o["view_dist"], dtype=np.float32)
        vi = np.asarray(o["view_item"], dtype=np.int64)
        cat_cnt = np.bincount(np.clip(vc, 0, N_CAT - 1), minlength=N_CAT)[:N_CAT].astype(np.float32) / len(vc)
        cat_min = np.ones(N_CAT, dtype=np.float32)
        item_cnt = np.zeros(self.n_core + 1, dtype=np.float32)
        item_min = np.ones(self.n_core + 1, dtype=np.float32)
        for c, d, it in zip(vc, vd, vi):
            if it == 0 and c == 0:
                continue
            cat_min[min(c, N_CAT - 1)] = min(cat_min[min(c, N_CAT - 1)], d)
            k = self.core_of[it]
            item_cnt[k] += 1.0 / len(vc)
            item_min[k] = min(item_min[k], d)
        ent = np.asarray(o["ent_feat"], dtype=np.float32).reshape(-1)
        reason = np.zeros(N_REASON, dtype=np.float32)
        reason[min(int(o["last_reason"]), N_REASON - 1)] = 1.0
        dt = np.array([min(float(o["dt_ticks"]) / 100.0, 5.0)], dtype=np.float32)
        return np.concatenate([np.asarray(o["self"], dtype=np.float32), np.asarray(o["clock"], dtype=np.float32), inv, tot, hist.reshape(-1),
                               cat_cnt, cat_min, item_cnt, item_min, ent, reason, dt, relv, tg.reshape(-1)]).astype(np.float32)

    def cands(self, o, rel=(), anon=False, actions=None):
        """(cand [K, cand_dim], mask [K]) of an observation. The last column is the progress of each command toward the nearest relevant target (blocks / 16, signed, the last column); the one before it is `seen` (0 never ... 1 four times or more)."""
        cmd = np.asarray(o["cand_cmd"], dtype=np.int64)
        item = np.asarray(o["cand_item"], dtype=np.int64)
        mask = np.asarray(o["cand_mask"], dtype=bool) & (cmd > 0)
        if actions is not None:                                   # the expert's own action space (catalogue `actions`); `wait` is always left so a list is never empty
            mask &= np.isin(cmd, list(actions) + [CMDS.index("wait")])
        # distraction filter: walking to or mining a log / coal / iron block of a group the router did not call relevant (v2 chain traces: the log expert mined coal ore,
        # the movement expert placed and mined a furnace for hundreds of steps)
        grp = self.group_of[item]
        mask &= ~(np.isin(cmd, (1, 2)) & (grp >= 0) & ~np.isin(grp, [g for g in rel if g < 3]))
        out = np.zeros((K, self.cand_dim), dtype=np.float32)
        out[np.arange(K), np.clip(cmd, 0, N_CMD - 1)] = 1.0
        out[np.arange(K), N_CMD + self.core_of[item]] = 1.0
        base = N_CMD + self.n_core + 1
        out[:, base] = (np.asarray(o["cand_ent"]) > 0).astype(np.float32)
        out[:, base + 1:base + 9] = np.asarray(o["cand_feat"], dtype=np.float32)
        have = self.inventory(o)
        out[:, base + 9] = [min(have.get(int(i), 0) / 64.0, 1.0) if i else 0.0 for i in item]
        cs = o.get("cand_scan")
        if cs is not None and rel:
            _, g = self.targets(o, rel)
            if g is not None:
                out[:, base + 11] = np.asarray(cs, dtype=np.float32)[:, g]
        sn = o.get("cand_seen")                                  # the memory a stateless policy lacks: the bot stood near this destination in its last 24 commands
        if sn is not None:
            out[:, base + 10] = np.asarray(sn, dtype=np.float32)
        out[~mask] = 0.0
        return out, mask


def old_act_sample(params, ctx, cand, mask, key):
    logits, v = policy.forward(params, ctx, cand, mask)
    a = jnp.argmax(logits + jax.random.gumbel(key, logits.shape), axis=-1)
    logp = jax.nn.log_softmax(logits)[jnp.arange(logits.shape[0]), a]
    return a, logp, v


def random_obs(rng, n_items, i):
    """An observation with the simulator's shapes, full of odd values: empty rays, categories out of range, repeated items, no scan, no candidates."""
    ints = lambda lo, hi, n: rng.integers(lo, hi, n).tolist()
    fl = lambda *s: rng.random(s).round(3).tolist()
    items = min(n_items, 80)
    n_c = int(rng.integers(0, 65))
    pad = lambda v, z: v + [z] * (64 - len(v))
    sparse = rng.random(128) < 0.5
    o = {"grid": ints(-2, 14, 405), "self": fl(20), "clock": fl(3), "ent_feat": fl(8, 5), "last_reason": int(rng.integers(0, 20)), "dt_ticks": float(rng.integers(0, 900)),
         "view_cat": np.where(sparse, 0, rng.integers(0, 13, 128)).tolist(), "view_item": np.where(sparse & (rng.random(128) < 0.8), 0, rng.integers(0, items, 128)).tolist(),
         "view_dist": fl(128), "inv_item": ints(0, items, 36), "inv_count": (rng.integers(0, 65, 36) / 64.0).tolist(), "cand_cmd": pad(ints(0, 13, n_c), 0),
         "cand_item": pad(ints(0, items, n_c), 0), "cand_ent": ints(0, 2, 64), "cand_feat": fl(64, 8), "cand_mask": pad((rng.random(n_c) < 0.9).tolist(), False)}
    if i % 5:
        sc = rng.random((NG, M, 5)).round(2)                                 # rounded: equal distances, so the order of ties counts
        sc[..., 3] = sc[..., 3].round(1)
        sc[..., 4] = rng.random((NG, M)) < 0.6
        o["scan"] = sc.reshape(-1).tolist()
        o["cand_scan"] = fl(64, NG)
    if i % 3:
        o["cand_seen"] = fl(64)
    return o


class FeaturesE4(unittest.TestCase):
    def test_e4_ctx_cands_targets_equal_the_old_ones_bit_for_bit(self):
        cat = catalog.load()
        # the catalogue's items first so that the random ids meet logs, planks, ores and `other`
        vocab = ["none"] + list(cat["items"]) + [f"thing_{i}" for i in range(40)]
        new, old = features.Featurizer(vocab, cat["items"]), OldFeaturizer(vocab, cat["items"])
        rng = np.random.default_rng(4)
        for i in range(300):
            o = random_obs(rng, len(vocab), i)
            rel = [(), (0,), (1, 2), (2,), (4,), (3, 0)][i % 6]
            anon = i % 4 == 0
            acts = [None, (1, 2, 12), (5,)][i % 3]
            for a, b, what in [(new.ctx(o, rel, anon), old.ctx(o, rel, anon), "ctx"), *zip(new.cands(o, rel, anon, acts), old.cands(o, rel, anon, acts), ("cand", "mask"))]:
                self.assertEqual((a.dtype, a.shape), (b.dtype, b.shape), f"{what} {i}")
                self.assertTrue(np.array_equal(a, b), f"{what} {i}: {np.argwhere(a != b)[:5].tolist()}")
            ta, ga = new.targets(o, rel, anon)
            tb, gb = old.targets(o, rel, anon)
            self.assertTrue(np.array_equal(ta, tb) and ga == gb, f"targets {i}")


class PolicyE4(unittest.TestCase):
    def test_e4_padded_batches_act_like_unpadded_ones(self):
        params = policy.init(jax.random.PRNGKey(0), 30, 12, 16)
        params["s2"]["w"] = params["s2"]["w"] * 100.0                        # scores far enough apart to matter
        rng = np.random.default_rng(1)
        for n in (1, 3, 8, 9, 13, 32, 33):
            ctx = rng.standard_normal((n, 30)).astype(np.float32)
            cand = rng.standard_normal((n, 24, 12)).astype(np.float32)
            mask = rng.random((n, 24)) < 0.7
            mask[:, 0] = True
            key = jax.random.PRNGKey(n)
            a, lp, v = policy.act_sample(params, ctx, cand, mask, key)
            a0, lp0, v0 = old_act_sample(params, ctx, cand, mask, key)
            self.assertEqual((len(a), a.dtype), (n, np.asarray(a0).dtype))
            np.testing.assert_array_equal(a, np.asarray(a0))
            np.testing.assert_allclose(lp, np.asarray(lp0), rtol=0, atol=1e-5)
            np.testing.assert_allclose(v, np.asarray(v0), rtol=0, atol=1e-5)
            g, gv = policy.act_greedy(params, ctx, cand, mask)
            logits, v1 = policy.forward(params, ctx, cand, mask)
            np.testing.assert_array_equal(g, np.asarray(jnp.argmax(logits, axis=-1)))
            np.testing.assert_allclose(gv, np.asarray(v1), rtol=0, atol=1e-5)


if __name__ == "__main__":
    unittest.main()
