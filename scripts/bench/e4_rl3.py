"""Efficiency unit E4 (TASK-20261206-093): timings of the rl3 trainer on the CPU. Prints `BENCH` lines.

  scripts/rl3-py.sh scripts/bench/e4_rl3.py [--root /out/DIR] [--only move,pit,parts] [--reps 3]

`--root` imports `rl3` from another directory (an older version, for before/after); the default is this repository.
"""
import argparse
import sys
import time

ap = argparse.ArgumentParser()
ap.add_argument('--root', default='/w')
ap.add_argument('--only', default='parts,move,eval,pit')
ap.add_argument('--reps', type=int, default=3)
ap.add_argument('--envs', type=int, default=64)
ap.add_argument('--T', type=int, default=32)
a = ap.parse_args()
sys.path.insert(0, a.root)

import jax, jax.numpy as jnp  # noqa: E402
import optax  # noqa: E402
from rl3 import sim as S, gen as G, env as E, obs as O, ppo, pitsim as P, pitppo  # noqa: E402


def bench(case, size, fn, steps, reps=a.reps):
    """First call (compile + run), then the fastest of `reps` calls."""
    t = time.perf_counter(); jax.block_until_ready(fn()); first = time.perf_counter() - t
    best = 1e9
    for _ in range(reps):
        t = time.perf_counter(); jax.block_until_ready(fn()); best = min(best, time.perf_counter() - t)
    print(f'BENCH {case} size={size} compile_s={max(0.0, first - best):.2f} seconds={best:.4f} steps_per_s={steps / best:.0f}', flush=True)


key = jax.random.PRNGKey(0)
only = a.only.split(',')
n, T = a.envs, a.T
if set(only) & {'parts', 'move', 'eval'}:
    bank = jax.jit(G.make_bank)(key, E.scen_ids(70))
    st = E.reset_all(bank, jax.random.PRNGKey(1), n, 0.35)
    act = jnp.full(n, S.A_WAIT, jnp.int32)
if 'parts' in only:
    f_obs = jax.jit(jax.vmap(O.observe_packed)); f_mask = jax.jit(jax.vmap(S.valid_mask))
    f_step = jax.jit(jax.vmap(lambda s, x: S.step(s, x, 1.0, 1.0)))
    f_sb = jax.jit(E.step_batch)
    f_rays = jax.jit(jax.vmap(O.rays_of))
    bench('move.observe', n, lambda: f_obs(st), n, 20)
    bench('move.rays', n, lambda: f_rays(st), n, 20)
    bench('move.mask', n, lambda: f_mask(st), n, 20)
    bench('move.step', n, lambda: f_step(st, act), n, 20)
    bench('move.step_batch', n, lambda: f_sb(st, act, bank, key, 1.0, 0.35), n, 20)
if 'move' in only:
    params = ppo.init_params(jax.random.PRNGKey(2))
    rollout = ppo.make_rollout(n, T, 0.995, 0.95)
    bench('move.rollout', f'{n}x{T}', lambda: rollout(params, st, bank, key, 1.0, 0.35, 1.0)[1]['ret'], n * T)
if 'eval' in only:
    hold = jax.jit(G.make_bank)(jax.random.PRNGKey(4), E.scen_ids(n, (1 / 7,) * 7))
    for i in range(2):          # train() calls this with new parameters every --eval-every updates
        params = ppo.init_params(jax.random.PRNGKey(5 + i))
        t = time.perf_counter(); ppo.evaluate(ppo.greedy_policy(params), hold, jax.random.PRNGKey(99), n, 0.0, 1.0); s = time.perf_counter() - t
        print(f'BENCH move.eval_call{i + 1} size={n}x{S.HORIZON} seconds={s:.2f} steps_per_s={n * S.HORIZON / s:.0f}', flush=True)
if 'pit' in only:
    pn, pT = 8, 8
    ps = pitppo.reset_b(jax.random.PRNGKey(3), pn)
    f_obs = jax.jit(jax.vmap(P.observe)); f_step = jax.jit(jax.vmap(P.step))
    _, _, idx, _ = f_obs(ps)
    z = jnp.zeros(pn, jnp.int32)
    bench('pit.observe', pn, lambda: f_obs(ps), pn)
    bench('pit.step', pn, lambda: f_step(ps, z, idx), pn)
    pp = pitppo.init_params(jax.random.PRNGKey(6))
    roll = pitppo.make_rollout(pn, pT)
    bench('pit.rollout', f'{pn}x{pT}', lambda: roll(pp, ps, key)[1]['ret'], pn * pT, 2)
    for i in range(2):
        pp = pitppo.init_params(jax.random.PRNGKey(7 + i))
        t = time.perf_counter(); pitppo.episode_stats(pitppo.net_policy(pp), jax.random.PRNGKey(777), pn); s = time.perf_counter() - t
        print(f'BENCH pit.eval_call{i + 1} size={pn}x{P.MAX_STATIONS} seconds={s:.2f} steps_per_s={pn * P.MAX_STATIONS / s:.0f}', flush=True)
