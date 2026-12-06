"""Efficiency unit E4 (TASK-20261206-093): timings of the moe package on the CPU, on synthetic observations of the simulator's shapes. Prints `BENCH` lines.

  scripts/rl3-py.sh scripts/bench/e4_moe.py [--root /out/DIR] [--only feat,act,ppo,router]

`--root` imports `moe` from another directory (an older version, for before/after); the default is this repository.
"""
import argparse
import json
import sys
import time

ap = argparse.ArgumentParser()
ap.add_argument('--root', default='/w')
ap.add_argument('--only', default='feat,act,ppo,router')
a = ap.parse_args()
sys.path.insert(0, a.root)

import jax  # noqa: E402
import numpy as np  # noqa: E402
from moe import catalog, features as F, policy, ppo, router, rules, train  # noqa: E402

cat = catalog.load()
vocab = ['none'] + list(cat['items']) + [f'thing_{i}' for i in range(1900)]
feat = F.Featurizer(vocab, cat['items'])
rng = np.random.default_rng(0)


def obs():
    """An observation as the JSON parser gives it (lists of numbers)."""
    n_c = int(rng.integers(8, 64))
    ints = lambda hi, n: rng.integers(0, hi, n).tolist()
    fl = lambda *s: rng.random(s).round(4).tolist()
    sc = rng.random((F.NG, F.M, 5)).round(4); sc[..., 4] = rng.random((F.NG, F.M)) < 0.7
    pad = lambda v, z: v + [z] * (64 - len(v))
    return {'grid': ints(11, 405), 'self': fl(20), 'clock': fl(3), 'ent_feat': fl(8, 5), 'last_reason': 0, 'dt_ticks': 20.0, 'view_cat': ints(11, 128), 'view_item': ints(60, 128), 'view_dist': fl(128),
            'inv_item': ints(60, 12) + [0] * 24, 'inv_count': fl(36), 'cand_cmd': pad((1 + rng.integers(0, 12, n_c)).tolist(), 0), 'cand_item': pad(ints(60, n_c), 0), 'cand_ent': ints(2, 64),
            'cand_feat': fl(64, 8), 'cand_mask': pad([True] * n_c, False), 'cand_seen': fl(64), 'cand_scan': fl(64, F.NG), 'scan': sc.reshape(-1).tolist(), 'progress': [0.0] * 26}


def bench(case, size, fn, n, reps=5, unit='us_per_unit'):
    best = 1e9
    for _ in range(reps):
        t = time.perf_counter(); fn(); best = min(best, time.perf_counter() - t)
    print(f'BENCH {case} size={size} seconds={best:.5f} {unit}={best / n * 1e6:.1f}', flush=True)


only = a.only.split(',')
O = [obs() for _ in range(200)]
rel = (1, 2)
goal = train.Goal(catalog.experts(cat)['raw_iron'], feat)
if 'feat' in only:
    lines = [json.dumps({'obs': o}, separators=(',', ':')) for o in O]
    bench('moe.json_parse', 200, lambda: [json.loads(x) for x in lines], 200)
    bench('moe.ctx', 200, lambda: [feat.ctx(o, rel) for o in O], 200)
    bench('moe.cands', 200, lambda: [feat.cands(o, rel, False, None) for o in O], 200)
    bench('moe.potential', 200, lambda: [goal.potential(feat, o) for o in O], 200)
params = policy.init(jax.random.PRNGKey(0), feat.ctx_dim, feat.cand_dim, 64)
ctx = np.stack([feat.ctx(o, rel) for o in O[:32]])
cc = [feat.cands(o, rel) for o in O[:32]]
cand, mask = np.stack([c[0] for c in cc]), np.stack([c[1] for c in cc])
if 'act' in only:
    # a training run sees every number of live bots and several candidate-list lengths
    key = jax.random.PRNGKey(1)
    t = time.perf_counter(); shapes = 0
    for b in range(1, 25):
        for k in (24, 40, 64):
            out = policy.act_sample(params, ctx[:b], cand[:b, :k], mask[:b, :k], key); np.asarray(out[0]); shapes += 1
    print(f'BENCH moe.act_new_shapes size={shapes} seconds={time.perf_counter() - t:.2f}', flush=True)
    bench('moe.act_call', 'B=8', lambda: [np.asarray(policy.act_sample(params, ctx[:8], cand[:8, :40], mask[:8, :40], key)[0]) for _ in range(100)], 100)
if 'ppo' in only:
    trajs = []
    for e in range(16):
        tj = ppo.Traj()
        for i in range(256):
            j = (e + i) % 32
            tj.add(ctx[j], cand[j], mask[j], int(np.argmax(mask[j])), -1.0, 0.1, float(i % 7 == 0), float(i % 50 == 49), 0.2)
        trajs.append(tj)
    bench('moe.batch_of', 4096, lambda: ppo.batch_of(trajs), 4096)
    data = ppo.batch_of(trajs)
    opt, step = ppo.make_update()
    st = opt.init(params)
    up = lambda: ppo.update(params, st, step, data, np.random.default_rng(0), 3, 512)
    up()
    bench('moe.update', '4096x3ep', up, 4096 * 3, 3)
if 'router' in only:
    rl = rules.Rules(cat)
    t = time.perf_counter(); rows = router.sample(cat, rl, np.random.default_rng(1), 20000); print(f'BENCH moe.router_sample size=20000 seconds={time.perf_counter() - t:.2f}', flush=True)
    r = router.GBRouter(cat, 'xgb')
    bench('moe.router_matrix', 20000, lambda: r.matrix(rows), 20000, 3)
    t = time.perf_counter(); r.fit(rows, rounds=30); print(f'BENCH moe.router_fit_xgb size=20000x30rounds seconds={time.perf_counter() - t:.2f}', flush=True)
    bench('moe.router_route', 300, lambda: [r.route(g, am, inv, info) for inv, g, am, info, _ in rows[:300]], 300, 3)
