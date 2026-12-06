"""Batched environment: a bank of worlds on the device, auto-reset by copying a bank entry into the finished environment."""
import jax
import jax.numpy as jnp
from . import sim as S
from . import gen as G
from .obs import observe

# the training mix over scenarios 0..6 (column gap end rim wall lake cliff)
MIX = (0.14, 0.16, 0.16, 0.20, 0.12, 0.11, 0.11)


def scen_ids(n, mix=MIX):
    reps = [max(1, round(n * m)) for m in mix]
    ids = sum(([i] * r for i, r in enumerate(reps)), [])
    return jnp.array((ids * 2)[:n] if len(ids) < n else ids[:n], jnp.int32)


def take(bank, idx):
    return jax.tree_util.tree_map(lambda a: a[idx], bank)


def reset_one(bank, idx, key, p_pert):
    return G.state_from(take(bank, idx), key, p_pert)


def reset_all(bank, key, n, p_pert):
    k1, k2 = jax.random.split(key)
    idx = jax.random.randint(k1, (n,), 0, bank['w'].shape[0])
    keys = jax.random.split(k2, n)
    return jax.vmap(lambda i, k: reset_one(bank, i, k, p_pert))(idx, keys)


def _few(n):
    """How many finished environments a step handles one by one before it falls back to the whole batch."""
    return min(n, max(4, n // 16))


def own_left(w, arr):
    """`S.own_count` of every world where `arr` holds (elsewhere unspecified): a world is 92 k cells and few environments arrive in one step."""
    n, k = arr.shape[0], _few(arr.shape[0])
    count = jax.vmap(S.own_count)

    def few(w):
        i = jnp.nonzero(arr, size=k, fill_value=0)[0]
        return jnp.zeros(n, jnp.int32).at[i].set(count(w[i]))
    return jax.lax.cond(jnp.sum(arr) <= k, few, count, w)


def reset_worlds(w, bank_w, idx, done):
    """w[i] = bank_w[idx[i]] where done[i]; the other worlds stay (and are not copied when few are done)."""
    n, k = done.shape[0], _few(done.shape[0])

    def few(w):
        i = jnp.nonzero(done, size=k, fill_value=n)[0]                 # n: out of range, dropped
        return w.at[i].set(bank_w[idx[jnp.minimum(i, n - 1)]], mode='drop')

    def whole(w):
        return jnp.where(done[:, None, None, None], bank_w[idx], w)
    return jax.lax.cond(jnp.sum(done) <= k, few, whole, w)


def draw_where(mask, k, fn, keys):
    """vmap(fn)(keys) where `mask` holds (zeros elsewhere, unless more than `k` hold: then everywhere). For random numbers that are thrown away when unread."""
    n, draw = mask.shape[0], jax.vmap(fn)

    def few(keys):
        i = jnp.nonzero(mask, size=k, fill_value=0)[0]
        return jax.tree_util.tree_map(lambda d: jnp.zeros((n,) + d.shape[1:], d.dtype).at[i].set(d), draw(keys[i]))
    return jax.lax.cond(jnp.sum(mask) <= k, few, draw, keys)


def step_open_batch(states, actions, shaping, p_noise):
    """vmap(S.step_open), with the random numbers of the perturbation (145 per environment, read once an episode) and of the other bots (most worlds have none)
    drawn only where they are read."""
    n, slots = actions.shape[0], actions.shape[0] * S.MAX_BOTS
    keys = jax.vmap(S.step_keys)(states.key)                                                             # [n, 4, 2]
    pert = draw_where(S.pert_fires(states), _few(n), S.perturb_draws, keys[:, 3])
    bkeys = jax.vmap(lambda k: jax.random.split(k, S.MAX_BOTS))(keys[:, 2]).reshape(slots, -1)
    d, u = draw_where(states.bots[..., 0].reshape(slots) > -500, min(slots, 2 * n), S.bot_draws, bkeys)    # about a quarter of the slots hold a bot
    bots = (d.reshape(n, S.MAX_BOTS), u.reshape(n, S.MAX_BOTS))
    return jax.vmap(lambda s, a, p, b: S.step_open(s, a, shaping, p_noise, p, b))(states, actions, pert, bots)


def step_batch(states, actions, bank, key, shaping, p_pert, p_noise=1.0):
    """Step every env; finished ones are replaced by a fresh world. Returns (next states, Out of the finished step, scenario ids of the finished step)."""
    ns, out = step_open_batch(states, actions, shaping, p_noise)
    out = out._replace(reward=S.end_reward(out.reward, out.arrived, out.died, own_left(ns.w, out.arrived)))
    n = actions.shape[0]
    k1, k2 = jax.random.split(key)
    idx = jax.random.randint(k1, (n,), 0, bank['w'].shape[0])
    keys = jax.random.split(k2, n)
    small = {name: v[idx] for name, v in bank.items() if name != 'w'}                   # the worlds are written by reset_worlds
    fresh = jax.vmap(lambda smp, k: G.state_from(dict(smp, w=None), k, p_pert))(small, keys)
    d = out.done
    merged = jax.tree_util.tree_map(lambda a, b: jnp.where(d.reshape((-1,) + (1,) * (a.ndim - 1)), b, a), ns._replace(w=None), fresh)
    merged = merged._replace(w=reset_worlds(ns.w, bank['w'], idx, d))
    return merged, out, states.scen, states.perturbed | out.perturbed_now


def observe_batch(states):
    return jax.vmap(observe)(states)


def mask_batch(states):
    return jax.vmap(S.valid_mask)(states)
