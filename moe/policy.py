"""A small candidate-scoring policy (one per expert) in JAX.

The context vector goes through two layers to a hidden vector h; every candidate row goes through two layers to c_k; the score of candidate k is
a small network over [c_k, c_k * h]; the value comes from h. Weights are shared over the K candidates, so the model does not depend on the order in
which the environment lists them. About 40 k parameters.
"""
import jax
import jax.numpy as jnp
import numpy as np

NEG = -1e9


def _lin(key, n_in, n_out, scale=1.0):
    return {"w": jax.random.normal(key, (n_in, n_out), dtype=jnp.float32) * (scale / np.sqrt(n_in)), "b": jnp.zeros((n_out,), dtype=jnp.float32)}


def init(key, ctx_dim, cand_dim, hidden=64):
    k = jax.random.split(key, 8)
    return {"c1": _lin(k[0], ctx_dim, hidden), "c2": _lin(k[1], hidden, hidden),
            "k1": _lin(k[2], cand_dim, hidden), "k2": _lin(k[3], hidden, hidden),
            "s1": _lin(k[4], 2 * hidden, hidden), "s2": _lin(k[5], hidden, 1, 0.01),
            "v1": _lin(k[6], hidden, hidden), "v2": _lin(k[7], hidden, 1, 1.0)}


def n_params(params):
    return int(sum(np.prod(x.shape) for x in jax.tree_util.tree_leaves(params)))


def _dense(p, x):
    return x @ p["w"] + p["b"]


def forward(params, ctx, cand, mask):
    """ctx [B, Dc], cand [B, K, Dk], mask [B, K] -> (masked logits [B, K], value [B])."""
    h = jnp.tanh(_dense(params["c2"], jnp.tanh(_dense(params["c1"], ctx))))
    c = jnp.tanh(_dense(params["k2"], jnp.tanh(_dense(params["k1"], cand))))
    s = jnp.tanh(_dense(params["s1"], jnp.concatenate([c, c * h[:, None, :]], axis=-1)))
    logits = _dense(params["s2"], s)[..., 0]
    v = _dense(params["v2"], jnp.tanh(_dense(params["v1"], h)))[..., 0]
    return jnp.where(mask, logits, NEG), v


MIN_BATCH = 8


def _padded(ctx, cand, mask):
    """The batch with empty rows appended up to a power of two (at least MIN_BATCH): the number of live bots changes from call to call and every new size would
    compile the policy again. An empty row changes nothing in the others, and the random draws of the first rows do not depend on how many follow (threefry)."""
    n = len(ctx)
    size = max(MIN_BATCH, 1 << (n - 1).bit_length())
    if size == n:
        return n, ctx, cand, mask
    pad = lambda x: np.concatenate([np.asarray(x), np.zeros((size - n,) + x.shape[1:], dtype=x.dtype)])
    return n, pad(ctx), pad(cand), pad(mask)


@jax.jit
def _sample(params, ctx, cand, mask, key):
    logits, v = forward(params, ctx, cand, mask)
    a = jnp.argmax(logits + jax.random.gumbel(key, logits.shape), axis=-1)
    logp = jax.nn.log_softmax(logits)[jnp.arange(logits.shape[0]), a]
    return a, logp, v


@jax.jit
def _greedy(params, ctx, cand, mask):
    logits, v = forward(params, ctx, cand, mask)
    return jnp.argmax(logits, axis=-1), v


def act_sample(params, ctx, cand, mask, key):
    """(actions, their log probabilities, values) as numpy arrays, one per row."""
    n, ctx, cand, mask = _padded(ctx, cand, mask)
    return tuple(np.asarray(x)[:n] for x in _sample(params, ctx, cand, mask, key))


def act_greedy(params, ctx, cand, mask):
    """(actions, values) as numpy arrays, one per row."""
    n, ctx, cand, mask = _padded(ctx, cand, mask)
    return tuple(np.asarray(x)[:n] for x in _greedy(params, ctx, cand, mask))


def trim(cand, mask):
    """Cut the candidate axis to the longest list in the batch (rounded up to a multiple of 8): the environment lists candidates first and pads after."""
    last = int(np.max(np.where(mask.any(axis=0))[0], initial=0)) + 1
    k = min(mask.shape[1], max(8, -(-last // 8) * 8))
    return cand[:, :k], mask[:, :k]


def save(path, params, meta):
    flat = {f"{k}/{kk}": np.asarray(vv) for k, v in params.items() for kk, vv in v.items()}
    np.savez(path, **flat, __meta__=np.frombuffer(__import__("json").dumps(meta).encode(), dtype=np.uint8))


def load(path):
    z = np.load(path, allow_pickle=False)
    params, meta = {}, __import__("json").loads(bytes(z["__meta__"]).decode())
    for k in z.files:
        if k == "__meta__":
            continue
        a, b = k.split("/")
        params.setdefault(a, {})[b] = jnp.asarray(z[k])
    return params, meta
